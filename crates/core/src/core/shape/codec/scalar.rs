// SPDX-License-Identifier: AGPL-3.0-or-later

use filament_exact::{
    Decimal, IeeeValue, IeeeWidth, Integer, Quantity, Rational, Timestamp, Uuid, Value, ValueType,
};

use super::{Codec, IntegerDomain, Interval, Refusal, Scalar, WireLimits};

impl<'s> Codec<'s, '_> {
    pub(super) fn encode_scalar(
        &mut self,
        scalar: &Scalar<'s>,
        value: &Value,
    ) -> Result<(), Refusal<'s>> {
        match (scalar, value) {
            (Scalar::Integer(range), Value::Integer(value)) => {
                self.encode_domain_integer(*range, value)
            }
            (
                Scalar::Rational {
                    numerator,
                    denominator,
                },
                Value::Rational(value),
            ) => {
                self.encode_domain_integer(*numerator, value.numerator())?;
                self.encode_domain_integer(*denominator, value.denominator())
            }
            (Scalar::Decimal { domain, .. }, Value::Decimal(decimal)) => {
                let domain = ValueType::Decimal(
                    domain
                        .checked_copy(self.bounds, self.storage)
                        .map_err(Refusal::Stopped)?,
                );
                if !domain
                    .admits(value, self.bounds, self.storage)
                    .map_err(Refusal::Stopped)?
                {
                    return Err(self.invalid("decimal-membership"));
                }
                let representation = decimal.representation();
                self.encode_integer(representation.coefficient())?;
                self.push(i128::from(representation.scale()))
            }
            (Scalar::Float(domain), Value::Float(value)) if domain.width() == value.width() => {
                self.push(i128::from(value.bits()))
            }
            (Scalar::Timestamp, Value::Timestamp(value)) => self.push(value.nanoseconds()),
            (Scalar::Uuid, Value::Uuid(value)) => self.push(i128::from_be_bytes(value.octets())),
            (
                Scalar::Quantity {
                    unit,
                    carrier,
                    declared,
                },
                Value::Quantity(quantity),
            ) if quantity.unit() == *unit => {
                self.check_quantity_declared(declared, value)?;
                if let Some(carrier) = carrier {
                    self.check_magnitude(carrier, quantity.magnitude())?;
                }
                self.encode_integer(quantity.magnitude().numerator())?;
                self.encode_integer(quantity.magnitude().denominator())
            }
            (Scalar::Identity(values), Value::ClockReference(reference)) => {
                for (rank, candidate) in values.iter().enumerate() {
                    let Value::ClockReference(candidate) = candidate else {
                        return Err(self.invalid("clock-identity-catalog"));
                    };
                    if candidate.universe() == reference.universe()
                        && candidate.text() == reference.text()
                    {
                        return self.push(rank as i128);
                    }
                }
                Err(self.invalid("clock-identity"))
            }
            (
                Scalar::Integer(_)
                | Scalar::Rational { .. }
                | Scalar::Decimal { .. }
                | Scalar::Float(_)
                | Scalar::JsonNumber
                | Scalar::Timestamp
                | Scalar::Uuid
                | Scalar::Quantity { .. }
                | Scalar::Identity(_),
                _,
            ) => Err(self.invalid("scalar-shape")),
        }
    }

    pub(super) fn decode_scalar(&mut self, scalar: &Scalar<'s>) -> Result<Value, Refusal<'s>> {
        match scalar {
            Scalar::Integer(range) => self.decode_domain_integer(*range).map(Value::Integer),
            Scalar::Rational {
                numerator,
                denominator,
            } => {
                let n = self.decode_domain_integer(*numerator)?;
                let d = self.decode_domain_integer(*denominator)?;
                self.rational(&n, &d).map(Value::Rational)
            }
            Scalar::Decimal { domain, .. } => {
                let c = self.decode_integer()?;
                let s = u32::try_from(self.take()?).map_err(|_| self.invalid("decimal-scale"))?;
                let decimal = Decimal::from_coefficient(c, s, self.bounds, self.storage)
                    .map_err(Refusal::Stopped)?;
                let domain = ValueType::Decimal(
                    domain
                        .checked_copy(self.bounds, self.storage)
                        .map_err(Refusal::Stopped)?,
                );
                let value = Value::Decimal(decimal);
                if !domain
                    .admits(&value, self.bounds, self.storage)
                    .map_err(Refusal::Stopped)?
                {
                    return Err(self.invalid("decimal-membership"));
                }
                Ok(value)
            }
            Scalar::Float(domain) => {
                let bits = self.take()?;
                match domain.width() {
                    IeeeWidth::Binary32 => u32::try_from(bits).map(IeeeValue::binary32),
                    IeeeWidth::Binary64 => u64::try_from(bits).map(IeeeValue::binary64),
                }
                .map(Value::Float)
                .map_err(|_| self.invalid("float-width"))
            }
            Scalar::JsonNumber => Err(self.invalid("json-number-layout")),
            Scalar::Timestamp => {
                let word = self.take()?;
                Timestamp::from_canonical_text(&word.to_string(), self.bounds, self.storage)
                    .map(Value::Timestamp)
                    .map_err(Refusal::Stopped)
            }
            Scalar::Uuid => {
                let bits = self.take()? as u128;
                let hex = format!("{bits:032x}");
                let text = format!(
                    "{}-{}-{}-{}-{}",
                    &hex[..8],
                    &hex[8..12],
                    &hex[12..16],
                    &hex[16..20],
                    &hex[20..]
                );
                Uuid::from_canonical_text(&text)
                    .map(Value::Uuid)
                    .map_err(|_| self.invalid("uuid"))
            }
            Scalar::Quantity {
                unit,
                carrier,
                declared,
            } => {
                let n = self.decode_integer()?;
                let d = self.decode_integer()?;
                let magnitude = self.rational(&n, &d)?;
                if let Some(carrier) = carrier {
                    self.check_magnitude(carrier, &magnitude)?;
                }
                let value = Value::Quantity(Quantity::new(magnitude, (*unit).clone()));
                self.check_quantity_declared(declared, &value)?;
                Ok(value)
            }
            Scalar::Identity(values) => {
                let rank = self.index(values.len())?;
                let Value::ClockReference(value) = &values[rank] else {
                    return Err(self.invalid("clock-identity-catalog"));
                };
                value
                    .checked_copy(self.bounds, self.storage)
                    .map(Value::ClockReference)
                    .map_err(Refusal::Stopped)
            }
        }
    }

    fn check_quantity_declared(
        &self,
        domain: &ValueType,
        value: &Value,
    ) -> Result<(), Refusal<'s>> {
        if matches!(domain, ValueType::BoundedQuantity(_))
            && !domain
                .admits(value, self.bounds, self.storage)
                .map_err(Refusal::Stopped)?
        {
            return Err(self.invalid("quantity-magnitude-domain"));
        }
        Ok(())
    }

    fn check_magnitude(&self, carrier: &Scalar<'s>, value: &Rational) -> Result<(), Refusal<'s>> {
        match carrier {
            Scalar::Integer(domain) if value.denominator() == &Integer::one() => {
                self.check_integer(*domain, value.numerator())
            }
            Scalar::Rational {
                numerator,
                denominator,
            } => {
                self.check_integer(*numerator, value.numerator())?;
                self.check_integer(*denominator, value.denominator())
            }
            Scalar::Decimal { domain, .. } => {
                let placed = domain
                    .place(value, self.bounds, self.storage)
                    .map_err(Refusal::Stopped)?;
                if placed.loss().is_none() {
                    Ok(())
                } else {
                    Err(self.invalid("quantity-decimal-membership"))
                }
            }
            Scalar::Integer(_)
            | Scalar::Float(_)
            | Scalar::JsonNumber
            | Scalar::Quantity { .. }
            | Scalar::Timestamp
            | Scalar::Uuid
            | Scalar::Identity(_) => Err(self.invalid("quantity-carrier")),
        }
    }

    fn rational(
        &self,
        numerator: &Integer,
        denominator: &Integer,
    ) -> Result<Rational, Refusal<'s>> {
        let result = Rational::from_parts(numerator, denominator, self.bounds, self.storage)
            .map_err(Refusal::Stopped)?;
        if result.numerator() != numerator || result.denominator() != denominator {
            return Err(self.invalid("noncanonical-rational"));
        }
        Ok(result)
    }

    fn word(&self, value: &Integer) -> Result<i128, Refusal<'s>> {
        value
            .to_decimal_text(self.bounds, self.storage)
            .map_err(Refusal::Stopped)?
            .as_str()
            .parse()
            .map_err(|_| self.invalid("integer-width"))
    }

    fn integer(&self, word: i128) -> Result<Integer, Refusal<'s>> {
        self.parse_integer(&word.to_string())
    }

    fn parse_integer(&self, text: &str) -> Result<Integer, Refusal<'s>> {
        WireLimits::new(self.bounds, self.storage)
            .parse_integer(text)
            .map_err(Refusal::Stopped)?
            .ok_or_else(|| self.invalid("integer-spelling"))
    }

    fn encode_integer(&mut self, value: &Integer) -> Result<(), Refusal<'s>> {
        let text = value
            .to_decimal_text(self.bounds, self.storage)
            .map_err(Refusal::Stopped)?;
        self.encode_octets(text.as_str().as_bytes())
    }

    fn encode_domain_integer(
        &mut self,
        domain: IntegerDomain<'s>,
        value: &Integer,
    ) -> Result<(), Refusal<'s>> {
        match domain {
            IntegerDomain::Inline(range) => {
                let word = self.word(value)?;
                self.check_word(range, word)?;
                self.push(word)
            }
            IntegerDomain::Exact { .. } | IntegerDomain::Unbounded => {
                self.check_integer(domain, value)?;
                self.encode_integer(value)
            }
        }
    }

    fn decode_domain_integer(&mut self, domain: IntegerDomain<'s>) -> Result<Integer, Refusal<'s>> {
        match domain {
            IntegerDomain::Inline(range) => {
                let word = self.take()?;
                self.check_word(range, word)?;
                self.integer(word)
            }
            IntegerDomain::Exact { .. } | IntegerDomain::Unbounded => {
                let value = self.decode_integer()?;
                self.check_integer(domain, &value)?;
                Ok(value)
            }
        }
    }

    fn check_integer(&self, domain: IntegerDomain<'s>, value: &Integer) -> Result<(), Refusal<'s>> {
        self.bounds.poll().map_err(Refusal::Stopped)?;
        match domain {
            IntegerDomain::Inline(range) => self.check_word(range, self.word(value)?),
            IntegerDomain::Exact { lower, upper } if (lower..=upper).contains(&value) => Ok(()),
            IntegerDomain::Exact { .. } => Err(self.invalid("integer-range")),
            IntegerDomain::Unbounded => Ok(()),
        }
    }

    fn decode_integer(&mut self) -> Result<Integer, Refusal<'s>> {
        let text = self.decode_octets(self.bounds.limits().text_input_bytes)?;
        let text = std::str::from_utf8(&text).map_err(|_| self.invalid("integer-spelling"))?;
        self.parse_integer(text)
    }

    fn check_word(&self, range: Interval, value: i128) -> Result<(), Refusal<'s>> {
        if !(range.lower..=range.upper).contains(&value) {
            return Err(self.invalid("integer-range"));
        }
        Ok(())
    }
}
