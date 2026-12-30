//! Exact ledger arithmetic: integer minor units, checked, rounded once.
use super::error::MathError;
use super::number::{div_half_even, to_i64};

/// Decimal digits of an [`FxMicros`] rate.
const RATE_DIGITS: u32 = 6;
const BPS_PER_UNIT: i128 = 10_000;

/// An amount in a currency's minor unit: cents of `Usd` and `Eur`, pence of
/// `Gbp`, centimes of `Chf`, and whole yen, which has no smaller unit.
#[derive(Clone, Copy, Debug, Default, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct Cents(pub i64);

/// A signed number of units held. A short position is negative.
#[derive(Clone, Copy, Debug, Default, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct Lots(pub i64);

/// Hundredths of a percent.
#[derive(Clone, Copy, Debug, Default, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct Bps(pub i64);

/// A positive exchange rate in millionths: major units of the quote currency
/// per major unit of the base currency, as rates are quoted.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct FxMicros(i64);

#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub enum Currency {
    Usd,
    Eur,
    Gbp,
    Chf,
    Jpy,
}

/// An amount and the currency it is in.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct Money {
    pub amount: Cents,
    pub currency: Currency,
}

/// A rate and the currencies it is between.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct FxRate {
    base: Currency,
    quote: Currency,
    rate: FxMicros,
}

impl Cents {
    pub fn checked_add(self, other: Self) -> Result<Self, MathError> {
        self.0
            .checked_add(other.0)
            .map(Self)
            .ok_or(MathError::Overflow)
    }

    pub fn checked_sub(self, other: Self) -> Result<Self, MathError> {
        self.0
            .checked_sub(other.0)
            .map(Self)
            .ok_or(MathError::Overflow)
    }

    /// The value of `lots` units at this price each.
    pub fn checked_mul(self, lots: Lots) -> Result<Self, MathError> {
        self.0
            .checked_mul(lots.0)
            .map(Self)
            .ok_or(MathError::Overflow)
    }

    /// This share of the amount, to the nearest minor unit, ties to even.
    pub fn checked_bps(self, share: Bps) -> Result<Self, MathError> {
        // Two i64 factors stay below 2^126.
        let exact = i128::from(self.0) * i128::from(share.0);
        to_i64(div_half_even(exact, BPS_PER_UNIT)?).map(Self)
    }
}

impl Lots {
    pub fn checked_add(self, other: Self) -> Result<Self, MathError> {
        self.0
            .checked_add(other.0)
            .map(Self)
            .ok_or(MathError::Overflow)
    }

    pub fn checked_sub(self, other: Self) -> Result<Self, MathError> {
        self.0
            .checked_sub(other.0)
            .map(Self)
            .ok_or(MathError::Overflow)
    }
}

impl FxMicros {
    pub const ONE: Self = Self(1_000_000);

    pub fn new(micros: i64) -> Result<Self, MathError> {
        if micros > 0 {
            Ok(Self(micros))
        } else {
            Err(MathError::InvalidRate)
        }
    }

    pub fn micros(self) -> i64 {
        self.0
    }
}

impl Currency {
    /// Decimal digits between the major and the minor unit.
    pub fn minor_digits(self) -> u32 {
        match self {
            Self::Usd | Self::Eur | Self::Gbp | Self::Chf => 2,
            Self::Jpy => 0,
        }
    }
}

impl Money {
    pub fn checked_add(self, other: Self) -> Result<Self, MathError> {
        self.same_currency(other)?;
        Ok(Self {
            amount: self.amount.checked_add(other.amount)?,
            ..self
        })
    }

    pub fn checked_sub(self, other: Self) -> Result<Self, MathError> {
        self.same_currency(other)?;
        Ok(Self {
            amount: self.amount.checked_sub(other.amount)?,
            ..self
        })
    }

    fn same_currency(self, other: Self) -> Result<(), MathError> {
        expect_currency(self.currency, other.currency)
    }
}

impl FxRate {
    /// A currency is worth exactly one of itself; any other rate between
    /// equal currencies is refused.
    pub fn new(base: Currency, quote: Currency, rate: FxMicros) -> Result<Self, MathError> {
        if base == quote && rate != FxMicros::ONE {
            return Err(MathError::InvalidRate);
        }
        Ok(Self { base, quote, rate })
    }

    /// The rate for a position already in the reporting currency.
    pub fn identity(currency: Currency) -> Self {
        Self {
            base: currency,
            quote: currency,
            rate: FxMicros::ONE,
        }
    }

    /// Convert an exact amount of base minor units, rounding once.
    fn convert(self, minor: i128) -> Result<Money, MathError> {
        // Between 10^4 (yen to cents) and 10^8 (cents to yen).
        let digits = RATE_DIGITS + self.base.minor_digits() - self.quote.minor_digits();
        let scaled = minor
            .checked_mul(i128::from(self.rate.0))
            .ok_or(MathError::Overflow)?;
        Ok(Money {
            amount: Cents(to_i64(div_half_even(scaled, 10_i128.pow(digits))?)?),
            currency: self.quote,
        })
    }
}

/// `amount` in the rate's quote currency, to the nearest minor unit, ties to
/// even.
pub fn convert_fx(amount: Money, rate: FxRate) -> Result<Money, MathError> {
    expect_currency(rate.base, amount.currency)?;
    rate.convert(i128::from(amount.amount.0))
}

/// The value of `position` at `price` a lot in the rate's quote currency.
/// The notional stays exact, so the mark rounds once and is refused only
/// when the mark itself does not fit.
pub fn mark_to_market(position: Lots, price: Money, rate: FxRate) -> Result<Money, MathError> {
    expect_currency(rate.base, price.currency)?;
    rate.convert(i128::from(position.0) * i128::from(price.amount.0))
}

fn expect_currency(expected: Currency, found: Currency) -> Result<(), MathError> {
    if expected == found {
        Ok(())
    } else {
        Err(MathError::CurrencyMismatch { expected, found })
    }
}
