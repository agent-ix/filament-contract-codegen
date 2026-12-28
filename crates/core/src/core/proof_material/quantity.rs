// SPDX-License-Identifier: AGPL-3.0-or-later
//! Finite Exact quantity observations outside the ordinary machine lanes.

use filament_exact::{
    compare_quantity, Bounds, ComparisonOperator, Decimal, DecimalType, Integer,
    NativeIntegerInterval, Outcome, Quantity, QuantityCarrier, Rational, Stop, StorageBudget,
};
use fsl_proof_ir::{shape::QuantityDomain, term::SiteId};

use super::{
    finite::Output,
    native::{coefficient_capacity, interval_capacity, ByteWords, RationalWords},
    signed_word, MaterialError,
};
use crate::core::physical_layout::{Activity, Domain, Word};

#[derive(Clone, Debug)]
pub(super) enum QuantityWords {
    Integer(ByteWords),
    Rational(RationalWords),
    Decimal(ByteWords),
    Singleton(usize),
    Empty,
}

impl QuantityWords {
    pub(super) fn plan<'a>(
        domain: QuantityDomain<'a>,
        site: SiteId,
        activity: Activity,
        execution: (&Bounds, &StorageBudget),
        output: &mut Output<'_>,
    ) -> Result<Option<Self>, MaterialError<'a>> {
        let (bounds, storage) = execution;
        use QuantityCarrier as Carrier;
        match domain {
            QuantityDomain::Carrier(carried) => match carried.carrier() {
                Carrier::Integer { domain, .. }
                    if NativeIntegerInterval::try_from(domain).is_err() =>
                {
                    let capacity = interval_capacity(domain, bounds)?;
                    Ok(Some(Self::Integer(ByteWords::plan(
                        capacity, activity, bounds, output,
                    )?)))
                }
                Carrier::Rational(domain)
                    if [domain.numerator(), domain.denominator()]
                        .into_iter()
                        .any(|interval| NativeIntegerInterval::try_from(interval).is_err()) =>
                {
                    let numerator = interval_capacity(domain.numerator(), bounds)?;
                    let denominator = interval_capacity(domain.denominator(), bounds)?;
                    Ok(Some(Self::Rational(RationalWords::plan(
                        numerator,
                        denominator,
                        activity,
                        bounds,
                        output,
                    )?)))
                }
                Carrier::Decimal(domain) if decimal_machine_span(domain).is_none() => {
                    let capacity = coefficient_capacity(bounds)?;
                    Ok(Some(Self::Decimal(ByteWords::plan(
                        capacity, activity, bounds, output,
                    )?)))
                }
                _ => Ok(None),
            },
            QuantityDomain::Bounded(domain) => {
                if let (Some(min), Some(max)) = (domain.min(), domain.max()) {
                    if min.magnitude() == max.magnitude() {
                        let singleton = output.word(
                            Domain::Unsigned {
                                minimum: 0,
                                maximum: 0,
                            },
                            activity,
                            bounds,
                        )?;
                        return Ok(Some(Self::Singleton(singleton)));
                    }
                    match compare_quantity(ComparisonOperator::Greater, min, max, bounds, storage) {
                        Ok(Outcome::Completed(true)) => {
                            output.word(Domain::Never, activity, bounds)?;
                            return Ok(Some(Self::Empty));
                        }
                        Ok(Outcome::Completed(false)) => {}
                        Ok(Outcome::Stopped(stop)) => return Err(stop.into()),
                        Err(_) => return Err(MaterialError::NoncanonicalSite(site)),
                    }
                }
                Self::observed(activity, bounds, output)
            }
            QuantityDomain::Unit(_) => Self::observed(activity, bounds, output),
        }
    }

    fn observed<'a>(
        activity: Activity,
        bounds: &Bounds,
        output: &mut Output<'_>,
    ) -> Result<Option<Self>, MaterialError<'a>> {
        if output.symbolic() {
            return Ok(None);
        }
        let capacity = coefficient_capacity(bounds)?;
        Ok(Some(Self::Rational(RationalWords::plan(
            capacity, capacity, activity, bounds, output,
        )?)))
    }

    pub(super) fn pack(
        &self,
        domain: QuantityDomain<'_>,
        original: &Quantity,
        slots: &mut [Word],
        bounds: &Bounds,
        storage: &StorageBudget,
    ) -> Result<Option<()>, Stop> {
        let magnitude = original.magnitude();
        match self {
            Self::Integer(physical) if magnitude.is_integer() => {
                physical.pack_coefficient(magnitude.numerator(), slots, bounds, storage)
            }
            Self::Rational(physical) => physical.pack(magnitude, slots, bounds, storage),
            Self::Decimal(physical) => {
                let QuantityDomain::Carrier(carried) = domain else {
                    return Ok(None);
                };
                let QuantityCarrier::Decimal(target) = carried.carrier() else {
                    return Ok(None);
                };
                let placed = target.place(magnitude, bounds, storage)?;
                if placed.loss().is_some() {
                    return Ok(None);
                }
                physical.pack_coefficient(
                    placed.value().representation().coefficient(),
                    slots,
                    bounds,
                    storage,
                )
            }
            Self::Singleton(lane) => {
                slots[*lane] = Word::I64(0);
                Ok(Some(()))
            }
            Self::Integer(_) | Self::Empty => Ok(None),
        }
    }

    pub(super) fn reify<'a>(
        &self,
        domain: QuantityDomain<'a>,
        slots: &[Word],
        site: SiteId,
        bounds: &Bounds,
        storage: &StorageBudget,
    ) -> Result<Quantity, MaterialError<'a>> {
        let invalid = || MaterialError::NoncanonicalSite(site);
        let unit = match domain {
            QuantityDomain::Unit(unit) => unit,
            QuantityDomain::Carrier(carried) => carried.unit(),
            QuantityDomain::Bounded(bounded) => bounded.unit(),
        };
        let magnitude = match self {
            Self::Integer(physical) => Rational::from_parts(
                &physical.reify_coefficient(slots, site, bounds, storage)?,
                &Integer::one(),
                bounds,
                storage,
            )?,
            Self::Rational(physical) => physical.reify(slots, site, bounds, storage)?,
            Self::Decimal(physical) => {
                let QuantityDomain::Carrier(carried) = domain else {
                    return Err(invalid());
                };
                let QuantityCarrier::Decimal(target) = carried.carrier() else {
                    return Err(invalid());
                };
                Decimal::from_coefficient(
                    physical.reify_coefficient(slots, site, bounds, storage)?,
                    target.max_scale(),
                    bounds,
                    storage,
                )?
                .representation()
                .to_rational(bounds, storage)?
            }
            Self::Singleton(lane) => {
                let (QuantityDomain::Bounded(domain), Some(Word::I64(0))) =
                    (domain, slots.get(*lane))
                else {
                    return Err(invalid());
                };
                return domain
                    .min()
                    .ok_or_else(invalid)?
                    .checked_copy(bounds, storage)
                    .map_err(Into::into);
            }
            Self::Empty => return Err(invalid()),
        };
        Ok(Quantity::new(magnitude, unit.clone()))
    }
}

/// The ordinary signed ABI interval at a decimal carrier's original target scale.
pub(super) fn decimal_machine_span(domain: &DecimalType) -> Option<(i128, i128)> {
    let lower = signed_word(domain.lower())?;
    let upper = signed_word(domain.upper())?;
    let shift = domain.max_scale() - domain.min_scale();
    let lift = |coefficient: i128| {
        if coefficient == 0 {
            Some(0)
        } else {
            10i128.checked_pow(shift)?.checked_mul(coefficient)
        }
    };
    let minimum = if lower < 0 { lift(lower)? } else { lower };
    let maximum = if upper > 0 { lift(upper)? } else { upper };
    Some((minimum, maximum))
}
