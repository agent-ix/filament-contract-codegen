// SPDX-License-Identifier: AGPL-3.0-or-later
//! Physical positions in a finite executable proof. Semantic values remain owner projections.

use std::mem::size_of;

use filament_exact::{Bounds, Needed, PhysicalStop, Stop, StorageBudget, StorageLease};
use ix_trace_rs::implements;

/// A primitive in the existing symbolic and concrete-playback ABI.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Primitive {
    Boolean,
    I64,
}

/// One primitive supplied at an indexed physical position.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Word {
    Boolean(bool),
    I64(i64),
}

impl Word {
    pub const fn primitive(self) -> Primitive {
        match self {
            Self::Boolean(_) => Primitive::Boolean,
            Self::I64(_) => Primitive::I64,
        }
    }

    const fn is_zero(self) -> bool {
        matches!(self, Self::Boolean(false) | Self::I64(0))
    }
}

/// A full signed i128 carried by two existing i64 playback positions.
///
/// The low word carries bits 0 through 63 and the high word carries bits 64 through 127.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Signed128 {
    pub low: i64,
    pub high: i64,
}

impl Signed128 {
    pub const fn split(value: i128) -> Self {
        Self {
            low: value as i64,
            high: (value >> 64) as i64,
        }
    }

    pub const fn join(self) -> i128 {
        ((self.high as i128) << 64) | (self.low.cast_unsigned() as i128)
    }

    /// Check the joint value in its original inclusive interval.
    pub fn in_range(self, minimum: i128, maximum: i128) -> bool {
        (minimum..=maximum).contains(&self.join())
    }

    /// Render this join over the original Rust i64 bindings.
    pub fn rust_join(low: &str, high: &str) -> String {
        format!("(((({high}) as i128) << 64) | ((({low}) as u64) as i128))")
    }
}

/// The active values of a lane, including unused bit patterns of bounded words.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Domain {
    Boolean,
    /// An active value is impossible at this recursive boundary or empty declaration.
    Never,
    /// One Unicode scalar, excluding surrogate code points.
    Unicode,
    Signed {
        minimum: i64,
        maximum: i64,
    },
    Unsigned {
        minimum: u64,
        maximum: u64,
    },
    /// The second word of one inclusive signed i128 range.
    SignedHigh {
        low: usize,
        minimum: i128,
        maximum: i128,
    },
    /// The second word of an unsigned interval offset wider than u64.
    UnsignedHigh {
        low: usize,
        maximum: u128,
    },
    /// A little-endian byte word with a zero tail beyond its declared active length.
    PackedBytes {
        length: usize,
        offset: u64,
    },
}

impl Domain {
    pub const fn primitive(self) -> Primitive {
        match self {
            Self::Boolean => Primitive::Boolean,
            Self::Never
            | Self::Unicode
            | Self::Signed { .. }
            | Self::Unsigned { .. }
            | Self::SignedHigh { .. }
            | Self::UnsignedHigh { .. }
            | Self::PackedBytes { .. } => Primitive::I64,
        }
    }

    fn is_valid(self) -> bool {
        match self {
            Self::Boolean | Self::Never | Self::Unicode | Self::PackedBytes { .. } => true,
            Self::Signed { minimum, maximum } => minimum <= maximum,
            Self::Unsigned { minimum, maximum } => minimum <= maximum,
            Self::SignedHigh {
                minimum, maximum, ..
            } => minimum <= maximum,
            Self::UnsignedHigh { maximum, .. } => maximum > u128::from(u64::MAX),
        }
    }

    /// Check an independent word against its lane, with no controller available.
    pub fn admits_word(self, word: Word) -> bool {
        self.admits(word, &|_| None)
    }

    fn admits(self, word: Word, word_at: &impl Fn(usize) -> Option<Word>) -> bool {
        match (self, word) {
            (Self::Boolean, Word::Boolean(_)) => true,
            (Self::Unicode, Word::I64(value)) => {
                u32::try_from(value).ok().and_then(char::from_u32).is_some()
            }
            (Self::Signed { minimum, maximum }, Word::I64(value)) => {
                (minimum..=maximum).contains(&value)
            }
            (Self::Unsigned { minimum, maximum }, Word::I64(value)) => {
                (minimum..=maximum).contains(&value.cast_unsigned())
            }
            (
                Self::SignedHigh {
                    low,
                    minimum,
                    maximum,
                },
                Word::I64(high),
            ) => {
                let Some(Word::I64(low)) = word_at(low) else {
                    return false;
                };
                Signed128 { low, high }.in_range(minimum, maximum)
            }
            (Self::UnsignedHigh { low, maximum }, Word::I64(high)) => {
                let Some(Word::I64(low)) = word_at(low) else {
                    return false;
                };
                Signed128 { low, high }.join().cast_unsigned() <= maximum
            }
            (Self::PackedBytes { length, offset }, Word::I64(value)) => {
                let Some(Word::I64(length)) = word_at(length) else {
                    return false;
                };
                let active = length.cast_unsigned().saturating_sub(offset).min(8);
                active == 8 || (value.cast_unsigned() >> (active * 8)) == 0
            }
            _ => false,
        }
    }

    /// The unsigned code of a Boolean, tag, length or other activity selector.
    fn selector(self, word: Word) -> Option<u64> {
        match (self, word) {
            (Self::Boolean, Word::Boolean(value)) => Some(u64::from(value)),
            (Self::Unsigned { .. }, Word::I64(value)) => Some(value.cast_unsigned()),
            (Self::Signed { .. }, Word::I64(value)) => u64::try_from(value).ok(),
            _ => None,
        }
    }

    fn has_selector(self, value: u64) -> bool {
        match self {
            Self::Boolean => value <= 1,
            Self::Signed { minimum, maximum } => {
                i64::try_from(value).is_ok_and(|value| (minimum..=maximum).contains(&value))
            }
            Self::Unsigned { minimum, maximum } => (minimum..=maximum).contains(&value),
            Self::Never
            | Self::Unicode
            | Self::SignedHigh { .. }
            | Self::UnsignedHigh { .. }
            | Self::PackedBytes { .. } => false,
        }
    }
}

/// A slot is active only if its earlier controller is active and selects it.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Activity {
    Always,
    When {
        controller: usize,
        minimum: u64,
        maximum: u64,
    },
}

/// A slot's complete primitive validity rule.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Lane {
    pub domain: Domain,
    pub activity: Activity,
}

/// Rust expressions for a slot's activation and canonical value.
pub struct RustValidity {
    pub active: String,
    pub value: String,
}

/// Failure to plan or validate an indexed physical representation.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum LayoutError {
    /// No owned material can be returned after this physical or caller stop.
    Stopped(Stop),
    /// The active domain or controller cannot describe this position.
    InvalidLane { position: usize },
    /// The number of raw positions disagrees with the plan.
    Arity { expected: usize, provided: usize },
    /// The raw position has a different Rust primitive.
    Primitive { position: usize },
    /// The active word falls outside its domain.
    Domain { position: usize },
    /// The inactive word is not the canonical padding.
    Padding { position: usize },
}

impl From<Stop> for LayoutError {
    fn from(stop: Stop) -> Self {
        Self::Stopped(stop)
    }
}

/// A finite representation's lanes in symbolic draw and playback order.
///
/// The builder admits the retained capacity before allocation. Controllers are relative
/// to this representation, so a site cannot depend on layout for another site.
#[derive(Debug)]
pub struct PhysicalSlots {
    lanes: Vec<Lane>,
    limit: usize,
    _lease: StorageLease,
}

impl PhysicalSlots {
    /// Reserve the original scope's finite slot capacity.
    #[implements("FR-025-AC-24")]
    pub fn new(
        limit: usize,
        bounds: &Bounds,
        storage: &StorageBudget,
    ) -> Result<Self, LayoutError> {
        bounds.poll()?;
        let bytes = limit
            .checked_mul(size_of::<Lane>())
            .ok_or_else(capacity_stop)?;
        let lease = storage.reserve(filament_exact::length_amount(bytes))?;
        let mut lanes = Vec::new();
        lanes.try_reserve_exact(limit).map_err(|_| {
            Stop::Physical(PhysicalStop::Allocation {
                requested_bytes: bytes,
            })
        })?;
        Ok(Self {
            lanes,
            limit,
            _lease: lease,
        })
    }

    /// Add the next physical lane. An invalid declaration does not advance the position.
    #[implements("FR-025-AC-24")]
    pub fn push(&mut self, lane: Lane, bounds: &Bounds) -> Result<usize, LayoutError> {
        bounds.poll()?;
        let position = self.lanes.len();
        if position == self.limit {
            return Err(capacity_stop().into());
        }
        let valid_activity = match lane.activity {
            Activity::Always => true,
            Activity::When {
                controller,
                minimum,
                maximum,
            } => self.lanes.get(controller).is_some_and(|selector| {
                minimum <= maximum
                    && selector.domain.has_selector(minimum)
                    && selector.domain.has_selector(maximum)
            }),
        };
        let valid_pair = match lane.domain {
            Domain::SignedHigh { low, .. } | Domain::UnsignedHigh { low, .. } => {
                matches!(self.lanes.get(low), Some(Lane {
                    domain: Domain::Unsigned { minimum: 0, maximum: u64::MAX },
                    activity,
                }) if *activity == lane.activity && low + 1 == position)
            }
            Domain::PackedBytes { length, offset } => {
                let Some(end) = offset.checked_add(1) else {
                    return Err(LayoutError::InvalidLane { position });
                };
                matches!(
                    (self.lanes.get(length), lane.activity),
                    (Some(Lane { domain: Domain::Unsigned { minimum: 0, maximum: capacity }, .. }),
                     Activity::When { controller, minimum, maximum })
                        if controller == length && minimum == end && maximum == *capacity
                )
            }
            _ => true,
        };
        if !lane.domain.is_valid() || !valid_activity || !valid_pair {
            return Err(LayoutError::InvalidLane { position });
        }
        self.lanes.push(lane);
        Ok(position)
    }

    /// The one physical order used by emit and replay.
    pub fn lanes(&self) -> &[Lane] {
        &self.lanes
    }

    /// Render the same physical rules used by playback over ordered Rust bindings.
    ///
    /// The emitter assigns each activation expression to the corresponding activation name
    /// before emitting the value expression for that slot.
    #[implements("FR-025-AC-24", "FR-060-AC-4")]
    pub fn rust_validity(
        &self,
        position: usize,
        binding: impl Fn(usize) -> String,
        activation: impl Fn(usize) -> String,
    ) -> Option<RustValidity> {
        let lane = self.lanes.get(position)?;
        let word = binding(position);
        let active = match lane.activity {
            Activity::Always => "true".to_owned(),
            Activity::When {
                controller,
                minimum,
                maximum,
            } => {
                let selector = binding(controller);
                let controller_active = activation(controller);
                let range = match self.lanes[controller].domain {
                    Domain::Signed { .. } => {
                        format!("(({selector}) >= {minimum}_i64 && ({selector}) <= {maximum}_i64)")
                    }
                    Domain::Boolean | Domain::Unsigned { .. } => {
                        format!("((({selector}) as u64) >= {minimum}_u64 && (({selector}) as u64) <= {maximum}_u64)")
                    }
                    Domain::Never
                    | Domain::Unicode
                    | Domain::SignedHigh { .. }
                    | Domain::UnsignedHigh { .. }
                    | Domain::PackedBytes { .. } => return None,
                };
                format!("({controller_active} && {range})")
            }
        };
        let domain = match lane.domain {
            Domain::Boolean => "true".to_owned(),
            Domain::Never => "false".to_owned(),
            Domain::Unicode => {
                format!("(({word}) >= 0 && ({word}) <= 0x10ffff && (({word}) < 0xd800 || ({word}) > 0xdfff))")
            }
            Domain::Signed { minimum, maximum } => {
                format!("(({word}) >= {minimum}_i64 && ({word}) <= {maximum}_i64)")
            }
            Domain::Unsigned { minimum, maximum } => {
                format!(
                    "((({word}) as u64) >= {minimum}_u64 && (({word}) as u64) <= {maximum}_u64)"
                )
            }
            Domain::SignedHigh {
                low,
                minimum,
                maximum,
            } => {
                let joined = Signed128::rust_join(&binding(low), &word);
                format!("({joined} >= {minimum}_i128 && {joined} <= {maximum}_i128)")
            }
            Domain::UnsignedHigh { low, maximum } => {
                let joined = Signed128::rust_join(&binding(low), &word);
                format!("(({joined} as u128) <= {maximum}_u128)")
            }
            Domain::PackedBytes { length, offset } => {
                let bytes = binding(length);
                let active = format!("(({bytes}) as u64).saturating_sub({offset}_u64).min(8)");
                format!("({active} == 8 || (({word}) as u64) >> ({active} * 8) == 0)")
            }
        };
        let padding = match lane.domain.primitive() {
            Primitive::Boolean => format!("!({word})"),
            Primitive::I64 => format!("(({word}) == 0_i64)"),
        };
        let activation = activation(position);
        Some(RustValidity {
            active,
            value: format!("(if {activation} {{ {domain} }} else {{ {padding} }})"),
        })
    }

    /// Validate all lanes before reconstructing any semantic value or calling the subject.
    #[implements("FR-025-AC-24")]
    pub fn validate(&self, words: &[Word], bounds: &Bounds) -> Result<(), LayoutError> {
        self.validate_indexed(words.len(), |position| words[position], bounds)
    }

    /// Read an existing typed playback record by position.
    pub fn validate_indexed(
        &self,
        count: usize,
        word_at: impl Fn(usize) -> Word,
        bounds: &Bounds,
    ) -> Result<(), LayoutError> {
        bounds.poll()?;
        if count != self.lanes.len() {
            return Err(LayoutError::Arity {
                expected: self.lanes.len(),
                provided: count,
            });
        }
        for (position, lane) in self.lanes.iter().enumerate() {
            bounds.poll()?;
            let word = word_at(position);
            if word.primitive() != lane.domain.primitive() {
                return Err(LayoutError::Primitive { position });
            }
            if self.activity_holds(lane.activity, &word_at, bounds)? {
                if !lane
                    .domain
                    .admits(word, &|position| Some(word_at(position)))
                {
                    return Err(LayoutError::Domain { position });
                }
            } else if !word.is_zero() {
                return Err(LayoutError::Padding { position });
            }
        }
        Ok(())
    }

    /// Whether a planned composite node is active in this site's physical vector.
    pub fn node_active(
        &self,
        activity: Activity,
        words: &[Word],
        bounds: &Bounds,
    ) -> Result<bool, LayoutError> {
        if words.len() != self.lanes.len() {
            return Err(LayoutError::Arity {
                expected: self.lanes.len(),
                provided: words.len(),
            });
        }
        self.activity_holds(activity, &|position| words[position], bounds)
            .map_err(Into::into)
    }

    fn activity_holds(
        &self,
        mut activity: Activity,
        word_at: &impl Fn(usize) -> Word,
        bounds: &Bounds,
    ) -> Result<bool, Stop> {
        while let Activity::When {
            controller,
            minimum,
            maximum,
        } = activity
        {
            bounds.poll()?;
            let Some(lane) = self.lanes.get(controller) else {
                return Ok(false);
            };
            let selector = lane.domain.selector(word_at(controller));
            if !selector.is_some_and(|value| (minimum..=maximum).contains(&value)) {
                return Ok(false);
            }
            activity = lane.activity;
        }
        Ok(true)
    }
}

fn capacity_stop() -> Stop {
    Stop::Physical(PhysicalStop::Capacity {
        requested: Needed::Unrepresentable,
    })
}

#[cfg(test)]
mod tests {
    use filament_exact::{Cancel, StorageClass, ValueLimits};
    use ix_trace_rs::trace;

    use super::*;

    fn bounds() -> Bounds {
        Bounds::new(
            ValueLimits {
                integer_bits: 128,
                decimal_digits: 128,
                scale_expansion: 128,
                text_input_bytes: 128,
                text_scalars: 128,
                normalized_scalars: 128,
                unit_edges: 128,
                value_occurrences: 128,
            },
            Cancel::default(),
        )
    }

    #[trace("FR-025-AC-24")]
    #[test]
    fn indexed_lanes_gate_nested_payloads_and_reject_noncanonical_draws() {
        let bounds = bounds();
        let storage = StorageBudget::new(StorageClass::Workspace, 4096);
        let mut slots = PhysicalSlots::new(3, &bounds, &storage).unwrap();
        slots
            .push(
                Lane {
                    domain: Domain::Boolean,
                    activity: Activity::Always,
                },
                &bounds,
            )
            .unwrap();
        slots
            .push(
                Lane {
                    domain: Domain::Unsigned {
                        minimum: 0,
                        maximum: 2,
                    },
                    activity: Activity::When {
                        controller: 0,
                        minimum: 1,
                        maximum: 1,
                    },
                },
                &bounds,
            )
            .unwrap();
        slots
            .push(
                Lane {
                    domain: Domain::Signed {
                        minimum: -40,
                        maximum: -1,
                    },
                    activity: Activity::When {
                        controller: 1,
                        minimum: 0,
                        maximum: 0,
                    },
                },
                &bounds,
            )
            .unwrap();

        // Zero in an inactive selector must not enable its zero-tag payload.
        let absent = [Word::Boolean(false), Word::I64(0), Word::I64(0)];
        assert_eq!(slots.validate(&absent, &bounds), Ok(()));
        let present = [Word::Boolean(true), Word::I64(0), Word::I64(-40)];
        assert_eq!(slots.validate(&present, &bounds), Ok(()));
        let other_arm = [Word::Boolean(true), Word::I64(2), Word::I64(0)];
        assert_eq!(slots.validate(&other_arm, &bounds), Ok(()));
        let source = slots
            .rust_validity(
                2,
                |index| ["present", "tag", "payload"][index].to_owned(),
                |index| ["p", "t", "v"][index].to_owned(),
            )
            .expect("the same indexed layout emits a payload guard");
        assert_eq!(
            source.active,
            "(t && (((tag) as u64) >= 0_u64 && ((tag) as u64) <= 0_u64))"
        );
        assert_eq!(
            source.value,
            "(if v { ((payload) >= -40_i64 && (payload) <= -1_i64) } else { ((payload) == 0_i64) })"
        );

        assert_eq!(
            slots.validate(
                &[Word::Boolean(false), Word::I64(0), Word::I64(-40)],
                &bounds
            ),
            Err(LayoutError::Padding { position: 2 })
        );
        assert_eq!(
            slots.validate(&[Word::Boolean(true), Word::I64(3), Word::I64(0)], &bounds),
            Err(LayoutError::Domain { position: 1 })
        );
        assert_eq!(
            slots.validate(
                &[Word::Boolean(true), Word::I64(0), Word::I64(-41)],
                &bounds
            ),
            Err(LayoutError::Domain { position: 2 })
        );
        assert_eq!(
            slots.validate(
                &[Word::Boolean(false), Word::I64(0), Word::Boolean(false)],
                &bounds
            ),
            Err(LayoutError::Primitive { position: 2 })
        );
        assert_eq!(
            slots.validate(&present[..2], &bounds),
            Err(LayoutError::Arity {
                expected: 3,
                provided: 2
            })
        );
        let extra = [present[0], present[1], present[2], Word::I64(0)];
        assert_eq!(
            slots.validate(&extra, &bounds),
            Err(LayoutError::Arity {
                expected: 3,
                provided: 4
            })
        );
    }

    #[trace("FR-025-AC-24")]
    #[test]
    fn planning_rejects_unfunded_capacity_and_nonpreceding_controllers() {
        let bounds = bounds();
        let storage = StorageBudget::new(StorageClass::Workspace, 0);
        assert!(matches!(
            PhysicalSlots::new(usize::MAX, &bounds, &storage),
            Err(LayoutError::Stopped(Stop::Physical(
                PhysicalStop::Capacity { .. }
            )))
        ));
        assert!(matches!(
            PhysicalSlots::new(1, &bounds, &storage),
            Err(LayoutError::Stopped(_))
        ));

        let storage = StorageBudget::new(StorageClass::Workspace, 4096);
        let mut slots = PhysicalSlots::new(1, &bounds, &storage).unwrap();
        let domain = Domain::Unsigned {
            minimum: 0,
            maximum: u64::MAX,
        };
        assert_eq!(
            slots.push(
                Lane {
                    domain,
                    activity: Activity::When {
                        controller: 0,
                        minimum: 0,
                        maximum: 0
                    },
                },
                &bounds
            ),
            Err(LayoutError::InvalidLane { position: 0 })
        );
        assert_eq!(
            slots.push(
                Lane {
                    domain,
                    activity: Activity::Always
                },
                &bounds
            ),
            Ok(0)
        );
        assert_eq!(slots.validate(&[Word::I64(-1)], &bounds), Ok(()));
    }

    #[trace("FR-025-AC-24", "FR-060-AC-4")]
    #[test]
    fn signed_words_keep_full_width_and_check_the_pair_before_replay() {
        for value in [i128::MIN, i128::from(i64::MIN) - 1, -1, 0, 1, i128::MAX] {
            assert_eq!(Signed128::split(value).join(), value);
        }
        let bounds = bounds();
        let storage = StorageBudget::new(StorageClass::Workspace, 4096);
        let mut slots = PhysicalSlots::new(2, &bounds, &storage).unwrap();
        let minimum = (1i128 << 64) - 1;
        let maximum = (1i128 << 64) + 1;
        slots
            .push(
                Lane {
                    domain: Domain::Unsigned {
                        minimum: 0,
                        maximum: u64::MAX,
                    },
                    activity: Activity::Always,
                },
                &bounds,
            )
            .unwrap();
        slots
            .push(
                Lane {
                    domain: Domain::SignedHigh {
                        low: 0,
                        minimum,
                        maximum,
                    },
                    activity: Activity::Always,
                },
                &bounds,
            )
            .unwrap();

        let validate = |value| {
            let Signed128 { low, high } = Signed128::split(value);
            slots.validate(&[Word::I64(low), Word::I64(high)], &bounds)
        };
        assert_eq!(
            validate(minimum - 1),
            Err(LayoutError::Domain { position: 1 })
        );
        assert_eq!(validate(minimum), Ok(()));
        assert_eq!(validate(maximum), Ok(()));
        assert_eq!(
            validate(maximum + 1),
            Err(LayoutError::Domain { position: 1 })
        );
    }

    #[trace("FR-060-AC-4")]
    #[test]
    fn impossible_active_subtree_refuses_and_an_inactive_tail_must_stay_zero() {
        let bounds = bounds();
        let storage = StorageBudget::new(StorageClass::Workspace, 4096);
        let mut slots = PhysicalSlots::new(2, &bounds, &storage).unwrap();
        slots
            .push(
                Lane {
                    domain: Domain::Unsigned {
                        minimum: 0,
                        maximum: 1,
                    },
                    activity: Activity::Always,
                },
                &bounds,
            )
            .unwrap();
        slots
            .push(
                Lane {
                    domain: Domain::Never,
                    activity: Activity::When {
                        controller: 0,
                        minimum: 1,
                        maximum: 1,
                    },
                },
                &bounds,
            )
            .unwrap();
        assert_eq!(
            slots.validate(&[Word::I64(0), Word::I64(0)], &bounds),
            Ok(())
        );
        assert_eq!(
            slots.validate(&[Word::I64(0), Word::I64(1)], &bounds),
            Err(LayoutError::Padding { position: 1 }),
        );
        assert_eq!(
            slots.validate(&[Word::I64(1), Word::I64(0)], &bounds),
            Err(LayoutError::Domain { position: 1 }),
        );
    }
}
