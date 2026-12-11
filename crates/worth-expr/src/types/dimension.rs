//! Type-level physical dimensions: integer exponents over the seven SI base
//! dimensions plus angle.

use std::fmt;

/// Exponents stay within `-16..=16`; products that leave the range deny.
const EXPONENT_BOUND: i8 = 16;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum BaseDimension {
    Length,
    Mass,
    Time,
    Current,
    Temperature,
    Amount,
    LuminousIntensity,
    Angle,
}

impl BaseDimension {
    pub(crate) const ALL: [Self; 8] = [
        Self::Length,
        Self::Mass,
        Self::Time,
        Self::Current,
        Self::Temperature,
        Self::Amount,
        Self::LuminousIntensity,
        Self::Angle,
    ];

    /// The name authored in `Quantity<...>` type arguments.
    pub const fn name(self) -> &'static str {
        match self {
            Self::Length => "length",
            Self::Mass => "mass",
            Self::Time => "time",
            Self::Current => "current",
            Self::Temperature => "temperature",
            Self::Amount => "amount",
            Self::LuminousIntensity => "luminous_intensity",
            Self::Angle => "angle",
        }
    }

    pub(super) fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|base| base.name() == name)
    }

    /// The exponent vector of this base dimension alone, in `ALL` order.
    const fn unit_exponents(self) -> [i8; 8] {
        match self {
            Self::Length => [1, 0, 0, 0, 0, 0, 0, 0],
            Self::Mass => [0, 1, 0, 0, 0, 0, 0, 0],
            Self::Time => [0, 0, 1, 0, 0, 0, 0, 0],
            Self::Current => [0, 0, 0, 1, 0, 0, 0, 0],
            Self::Temperature => [0, 0, 0, 0, 1, 0, 0, 0],
            Self::Amount => [0, 0, 0, 0, 0, 1, 0, 0],
            Self::LuminousIntensity => [0, 0, 0, 0, 0, 0, 1, 0],
            Self::Angle => [0, 0, 0, 0, 0, 0, 0, 1],
        }
    }
}

/// A dimension exponent vector, indexed in [`BaseDimension`] order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct ExpressionDimension {
    exponents: [i8; 8],
}

impl ExpressionDimension {
    pub const DIMENSIONLESS: Self = Self { exponents: [0; 8] };

    /// Returns `None` when an exponent is outside `-16..=16`.
    pub fn new(exponents: [i8; 8]) -> Option<Self> {
        exponents
            .iter()
            .all(|exponent| exponent.abs() <= EXPONENT_BOUND)
            .then_some(Self { exponents })
    }

    /// Catalog rows pass small literal exponents, well inside the bound.
    pub(super) const fn from_catalog(exponents: [i8; 8]) -> Self {
        Self { exponents }
    }

    pub const fn base(base: BaseDimension) -> Self {
        Self {
            exponents: base.unit_exponents(),
        }
    }

    pub const fn exponents(self) -> [i8; 8] {
        self.exponents
    }

    pub fn exponent(self, base: BaseDimension) -> i8 {
        let [length, mass, time, current, temperature, amount, luminous_intensity, angle] =
            self.exponents;
        match base {
            BaseDimension::Length => length,
            BaseDimension::Mass => mass,
            BaseDimension::Time => time,
            BaseDimension::Current => current,
            BaseDimension::Temperature => temperature,
            BaseDimension::Amount => amount,
            BaseDimension::LuminousIntensity => luminous_intensity,
            BaseDimension::Angle => angle,
        }
    }

    pub fn is_dimensionless(self) -> bool {
        self == Self::DIMENSIONLESS
    }

    /// The dimension of a product; `None` when an exponent leaves the range.
    pub fn multiply(self, other: Self) -> Option<Self> {
        self.combine(other, i8::checked_add)
    }

    /// The dimension of a quotient; `None` when an exponent leaves the range.
    pub fn divide(self, other: Self) -> Option<Self> {
        self.combine(other, i8::checked_sub)
    }

    /// The dimension of a square root; `None` when an exponent is odd.
    pub fn square_root(self) -> Option<Self> {
        let mut exponents = self.exponents;
        for exponent in &mut exponents {
            if *exponent % 2 != 0 {
                return None;
            }
            *exponent /= 2;
        }
        Some(Self { exponents })
    }

    fn combine(self, other: Self, op: fn(i8, i8) -> Option<i8>) -> Option<Self> {
        let mut exponents = [0; 8];
        let operands = self.exponents.into_iter().zip(other.exponents);
        for (exponent, (left, right)) in exponents.iter_mut().zip(operands) {
            *exponent = op(left, right)?;
        }
        Self::new(exponents)
    }
}

impl fmt::Display for ExpressionDimension {
    /// Renders the authored type-argument form, such as `length*length/time`.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.is_dimensionless() {
            return f.write_str("dimensionless");
        }
        let mut first = true;
        for (sign, separator) in [(1, "*"), (-1, "/")] {
            for base in BaseDimension::ALL {
                let exponent = self.exponent(base) * sign;
                for _ in 0..exponent.max(0) {
                    let prefix = match (first, sign) {
                        (true, 1) => "",
                        (true, _) => "1/",
                        _ => separator,
                    };
                    write!(f, "{prefix}{}", base.name())?;
                    first = false;
                }
            }
        }
        Ok(())
    }
}
