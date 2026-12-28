// SPDX-License-Identifier: AGPL-3.0-or-later
//! Canonical unsigned offsets for bounded exact integer draws.

use std::ops::Range;

use filament_exact::{Bounds, Integer, NativeIntegerInterval};

use super::{finite::Output, signed_word, MaterialError};
use crate::core::physical_layout::{Activity, Domain, Signed128, Word};

/// Map the inclusive checked native interval to offsets starting at zero.
/// The maximum offset bounds the active bits without computing the cardinality.
#[derive(Debug)]
pub struct IntegerOffset {
    minimum: i128,
    maximum_offset: u128,
    words: Range<usize>,
}

impl IntegerOffset {
    pub(super) fn plan<'a>(
        interval: NativeIntegerInterval,
        activity: Activity,
        bounds: &Bounds,
        output: &mut Output<'_>,
    ) -> Result<Self, MaterialError<'a>> {
        let minimum = interval.lower();
        let maximum_offset = interval.upper().abs_diff(minimum);
        let first = output.word_position();
        match u64::try_from(maximum_offset) {
            Ok(0) => {}
            Ok(maximum) => {
                output.word(
                    Domain::Unsigned {
                        minimum: 0,
                        maximum,
                    },
                    activity,
                    bounds,
                )?;
            }
            Err(_) => {
                let low = output.word(
                    Domain::Unsigned {
                        minimum: 0,
                        maximum: u64::MAX,
                    },
                    activity,
                    bounds,
                )?;
                output.word(
                    Domain::UnsignedHigh {
                        low,
                        maximum: maximum_offset,
                    },
                    activity,
                    bounds,
                )?;
            }
        }
        Ok(Self {
            minimum,
            maximum_offset,
            words: first..output.word_position(),
        })
    }

    /// Original inclusive lower bound, also the entire value of a singleton.
    pub const fn minimum(&self) -> i128 {
        self.minimum
    }

    /// Largest valid offset. Every larger bit pattern is spare.
    pub const fn maximum_offset(&self) -> u128 {
        self.maximum_offset
    }

    /// Little-endian offset words. A singleton has no draws.
    pub fn words(&self) -> Range<usize> {
        self.words.clone()
    }

    pub(super) fn pack(&self, value: &Integer, words: &mut [Word]) -> Option<()> {
        let value = signed_word(value)?;
        let offset = value.abs_diff(self.minimum);
        if value < self.minimum || offset > self.maximum_offset {
            return None;
        }
        let wide = Signed128::split(offset.cast_signed());
        match words.get_mut(self.words())? {
            [] => {}
            [low] => *low = Word::I64(wide.low),
            [low, high] => {
                *low = Word::I64(wide.low);
                *high = Word::I64(wide.high);
            }
            _ => return None,
        }
        Some(())
    }

    pub(super) fn reify(&self, words: &[Word]) -> Option<Integer> {
        let offset = match words.get(self.words())? {
            [] => 0,
            [Word::I64(low)] => u128::from(low.cast_unsigned()),
            [Word::I64(low), Word::I64(high)] => Signed128 {
                low: *low,
                high: *high,
            }
            .join()
            .cast_unsigned(),
            _ => return None,
        };
        if offset > self.maximum_offset {
            return None;
        }
        self.minimum.checked_add_unsigned(offset).map(Integer::from)
    }
}
