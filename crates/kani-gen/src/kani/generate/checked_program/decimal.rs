// SPDX-License-Identifier: AGPL-3.0-or-later
//! Read fixed-scale coefficients from the original checked Program slots.

use std::ops::Range;

use filament_codegen_core::core::{
    physical_layout::{Activity, Domain, Lane, Signed128},
    proof_material::{NodeLayout, SiteLayout},
};
use filament_exact::{Bounds, Decimal, Stop, StorageBudget, Value, ValueType};
use fsl_proof_ir::term::{Op, Program, Representation, Slot};
use ix_trace_rs::implements;

use super::sum::Bindings;
use crate::kani::generate::agreement::{self, DecimalCoefficient};

pub(super) fn is_decimal(program: &Program<'_>, slot: Slot) -> bool {
    matches!(
        program
            .slot_shape(slot)
            .and_then(|shape| program.shape_domain(shape)),
        Some(ValueType::Decimal(_))
    )
}

pub(super) fn draw<'p>(
    program: &Program<'_>,
    representation: &Representation,
    site: &'p SiteLayout,
) -> Option<&'p Range<usize>> {
    let ([slot], [root], Some(range)) = (
        representation.slots(),
        site.physical.nodes(),
        site.draw.as_ref(),
    ) else {
        return None;
    };
    if !is_decimal(program, *slot)
        || program.slot_shape(*slot) != Some(root.shape)
        || slot.site() != Some(representation.site())
        || root.words != (0..2)
        || range.len() != 2
    {
        return None;
    }
    coefficient_domain(root, site.physical.slots().lanes())?;
    Some(range)
}

fn coefficient_domain(root: &NodeLayout, lanes: &[Lane]) -> Option<(u32, (i128, i128))> {
    let [Lane {
        domain: Domain::Unsigned {
            minimum: 0,
            maximum: u64::MAX,
        },
        activity: Activity::Always,
    }, Lane {
        domain:
            Domain::SignedHigh {
                low,
                minimum,
                maximum,
            },
        activity: Activity::Always,
    }] = lanes
    else {
        return None;
    };
    if *low != root.words.start {
        return None;
    }
    Some((root.fixed_decimal_scale()?, (*minimum, *maximum)))
}

enum Operand<'a> {
    Draw(DecimalCoefficient),
    Literal(&'a Decimal),
}

impl Operand<'_> {
    fn scale(&self) -> u32 {
        match self {
            Self::Draw(draw) => draw.scale,
            Self::Literal(value) => value.representation().scale(),
        }
    }

    fn coefficient(
        self,
        scale: u32,
        bounds: &Bounds,
        storage: &StorageBudget,
    ) -> Result<Option<DecimalCoefficient>, Stop> {
        match self {
            Self::Draw(draw) => Ok((draw.scale == scale).then_some(draw)),
            Self::Literal(value) => DecimalCoefficient::from_literal(value, scale, bounds, storage),
        }
    }
}

fn operand<'p>(
    program: &'p Program<'_>,
    slot: Slot,
    packed: &Bindings<'_>,
    bounds: &Bounds,
) -> Result<Option<Operand<'p>>, Stop> {
    if !is_decimal(program, slot) {
        return Ok(None);
    }
    if let Some(packed) = packed.get(slot, bounds)? {
        let root = packed.root();
        let Some((scale, interval)) = packed
            .layout
            .slots()
            .lanes()
            .get(root.words.clone())
            .and_then(|lanes| coefficient_domain(root, lanes))
        else {
            return Ok(None);
        };
        return Ok(Some(Operand::Draw(DecimalCoefficient {
            interval,
            scale,
            expression: Signed128::rust_join(
                &packed.name(root.words.start),
                &packed.name(root.words.start + 1),
            ),
        })));
    }
    let Some(site) = slot.site() else {
        return Ok(None);
    };
    for instruction in program.site_instructions() {
        bounds.poll()?;
        if instruction.id() != site
            || !matches!(instruction.outputs(), [(output, _)] if *output == slot)
        {
            continue;
        }
        if let Op::Const(id) = instruction.operation() {
            if let Some(Value::Decimal(value)) = program.constant(*id) {
                return Ok(Some(Operand::Literal(value)));
            }
        }
    }
    Ok(None)
}

#[implements("FR-038-AC-4", "FR-060-AC-6")]
pub(super) fn comparison(
    operation: &str,
    program: &Program<'_>,
    left: Slot,
    right: Slot,
    packed: &Bindings<'_>,
    bounds: &Bounds,
    storage: &StorageBudget,
) -> Result<Option<String>, Stop> {
    let Some(left) = operand(program, left, packed, bounds)? else {
        return Ok(None);
    };
    let Some(right) = operand(program, right, packed, bounds)? else {
        return Ok(None);
    };
    let scale = if matches!(left, Operand::Literal(_)) {
        right.scale()
    } else {
        left.scale()
    };
    Ok(left
        .coefficient(scale, bounds, storage)?
        .zip(right.coefficient(scale, bounds, storage)?)
        .and_then(|(left, right)| agreement::decimal_comparison(operation, left, right)))
}
