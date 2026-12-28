// SPDX-License-Identifier: AGPL-3.0-or-later
//! The fixed-scale coefficient comparison of an admitted value clause.

use filament_exact::{Bounds, Decimal, Integer, Stop, StorageBudget};
use ix_trace_rs::implements;

use super::{ClauseInputSide, ClauseLeaf, ClauseTerm};
use crate::{
    core::rust_literal::i128_literal,
    kani::{
        generate::agreement::{self, DecimalCoefficient},
        identity::ValueClauseDecimalParameter,
    },
};

pub(super) struct Comparison<'a> {
    parameters: &'a [ValueClauseDecimalParameter],
    bounds: &'a Bounds,
    storage: &'a StorageBudget,
    stopped: Option<Stop>,
}

pub(super) fn coefficient_name(parameter: &ValueClauseDecimalParameter) -> String {
    format!("cg_decimal_{}", parameter.coefficient_words[0])
}

impl<'a> Comparison<'a> {
    pub(super) fn new(
        parameters: &'a [ValueClauseDecimalParameter],
        bounds: &'a Bounds,
        storage: &'a StorageBudget,
    ) -> Self {
        Self {
            parameters,
            bounds,
            storage,
            stopped: None,
        }
    }

    pub(super) fn stop(self) -> Option<Stop> {
        self.stopped
    }

    #[implements("FR-038-AC-4", "FR-060-AC-6")]
    pub(super) fn render(&mut self, left: &ClauseTerm, right: &ClauseTerm) -> Option<String> {
        let scale = match (left, right) {
            (ClauseTerm::DecimalInput { scale, .. }, _)
            | (_, ClauseTerm::DecimalInput { scale, .. }) => *scale,
            _ => return None,
        };
        let operands = self
            .operand(left, scale)
            .and_then(|left| self.operand(right, scale).map(|right| (left, right)));
        match operands {
            Ok((left, right)) => agreement::decimal_equality(left?, right?),
            Err(stop) => {
                self.stopped = Some(stop);
                None
            }
        }
    }

    fn operand(&self, term: &ClauseTerm, scale: u32) -> Result<Option<DecimalCoefficient>, Stop> {
        self.bounds.poll()?;
        match term {
            ClauseTerm::DecimalInput {
                words,
                scale: original,
            } if scale == *original => {
                let [low, high] = words.as_ref();
                if low.name != high.name
                    || low.side != ClauseInputSide::Parameter
                    || high.side != ClauseInputSide::Parameter
                    || low.leaf != ClauseLeaf::DecimalLow
                    || high.leaf != ClauseLeaf::DecimalHigh
                {
                    return Ok(None);
                }
                Ok(self.parameters.iter().find_map(|parameter| {
                    if parameter.parameter_name != low.name || parameter.scale != scale {
                        return None;
                    }
                    Some(DecimalCoefficient {
                        interval: (
                            parameter.coefficient_min.parse().ok()?,
                            parameter.coefficient_max.parse().ok()?,
                        ),
                        scale,
                        expression: coefficient_name(parameter),
                    })
                }))
            }
            ClauseTerm::DecimalLiteral {
                coefficient,
                scale: original,
            } => {
                let Ok(coefficient) = coefficient.parse::<i128>() else {
                    return Ok(None);
                };
                let coefficient = if scale == *original {
                    coefficient
                } else if scale == 0 {
                    let literal = Decimal::from_coefficient(
                        Integer::from(coefficient),
                        *original,
                        self.bounds,
                        self.storage,
                    )?;
                    let pair = literal.normalized();
                    if pair.scale() != 0 {
                        return Ok(None);
                    }
                    let text = pair
                        .coefficient()
                        .to_decimal_text(self.bounds, self.storage)?;
                    let Ok(coefficient) = text.as_str().parse::<i128>() else {
                        return Ok(None);
                    };
                    coefficient
                } else {
                    return Ok(None);
                };
                Ok(Some(DecimalCoefficient {
                    interval: (coefficient, coefficient),
                    scale,
                    expression: i128_literal(coefficient),
                }))
            }
            _ => Ok(None),
        }
    }
}
