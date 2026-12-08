//! Exact signed magnitudes, closed under negation.

#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

verus_items! {
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum Sign {
        Positive,
        Negative,
    }

    /// A signed magnitude on `[-(2^128 - 1), +(2^128 - 1)]`.
    ///
    /// Every 128-bit integer difference negates exactly: `i128::MIN` reverts to
    /// `+2^127`, which `i128` cannot hold. Build one with [`SignedDelta::new`],
    /// which gives zero its one sign. Its fields are private, so no caller
    /// outside this crate can build a negative zero.
    #[cfg(not(verus_keep_ghost))]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub struct SignedDelta {
        pub(crate) sign: Sign,
        pub(crate) magnitude: u128,
    }

    /// The verifier's view of [`SignedDelta`]. Verus refuses `pub open spec`
    /// functions over private fields, so only the verification build sees
    /// them public; every compiled build uses the private declaration.
    #[cfg(verus_keep_ghost)]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub struct SignedDelta {
        pub sign: Sign,
        pub magnitude: u128,
    }
}

impl std::fmt::Display for SignedDelta {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let sign = match self.sign {
            Sign::Positive => "+",
            Sign::Negative => "-",
        };
        write!(formatter, "{sign}{}", self.magnitude)
    }
}

#[cfg(verus_keep_ghost)]
verus! {
    impl SignedDelta {
        /// The integer this names.
        pub open spec fn value(self) -> int {
            match self.sign {
                Sign::Positive => self.magnitude as int,
                Sign::Negative => -(self.magnitude as int),
            }
        }

        /// Zero has one representation, so equal values are equal structures.
        pub open spec fn canonical(self) -> bool {
            self.magnitude == 0 ==> self.sign == Sign::Positive
        }
    }

    pub proof fn lemma_canonical_is_unique(left: SignedDelta, right: SignedDelta)
        requires left.canonical(), right.canonical(), left.value() == right.value(),
        ensures left == right,
    {}
}

merge_fn! {
    /// The canonical delta of one sign and magnitude.
    pub fn signed(sign: Sign, magnitude: u128) -> (delta: SignedDelta);
    ensures {
        delta.canonical(),
        delta.value() == (SignedDelta { sign, magnitude }).value(),
    }
    body {
        if magnitude == 0 {
            SignedDelta { sign: Sign::Positive, magnitude }
        } else {
            SignedDelta { sign, magnitude }
        }
    }
}

merge_fn! {
    /// Zero stays zero and every other delta flips its sign.
    pub fn negated(delta: SignedDelta) -> (negated: SignedDelta);
    ensures {
        negated.canonical(),
        negated.value() == -delta.value(),
        negated.magnitude == delta.magnitude,
    }
    body {
        match delta.sign {
            Sign::Positive => signed(Sign::Negative, delta.magnitude),
            Sign::Negative => signed(Sign::Positive, delta.magnitude),
        }
    }
}

merge_fn! {
    /// Whether one delta is at most another.
    pub fn at_most(left: SignedDelta, right: SignedDelta) -> (at_most: bool);
    ensures { at_most == (left.value() <= right.value()), }
    body {
        match (left.sign, right.sign) {
            (Sign::Positive, Sign::Positive) => left.magnitude <= right.magnitude,
            (Sign::Negative, Sign::Negative) => left.magnitude >= right.magnitude,
            (Sign::Negative, Sign::Positive) => true,
            (Sign::Positive, Sign::Negative) => left.magnitude == 0 && right.magnitude == 0,
        }
    }
}

impl SignedDelta {
    pub const ZERO: Self = Self {
        sign: Sign::Positive,
        magnitude: 0,
    };

    pub fn new(sign: Sign, magnitude: u128) -> Self {
        signed(sign, magnitude)
    }

    /// Exact for every delta, `i128::MIN` included.
    pub fn negate(self) -> Self {
        negated(self)
    }

    pub const fn sign(self) -> Sign {
        self.sign
    }

    pub const fn magnitude(self) -> u128 {
        self.magnitude
    }

    pub const fn is_zero(self) -> bool {
        self.magnitude == 0
    }

    pub fn from_i64(value: i64) -> Self {
        let sign = if value < 0 {
            Sign::Negative
        } else {
            Sign::Positive
        };
        signed(sign, u128::from(value.unsigned_abs()))
    }

    pub fn from_u64(value: u64) -> Self {
        signed(Sign::Positive, u128::from(value))
    }

    pub fn from_i128(value: i128) -> Self {
        let sign = if value < 0 {
            Sign::Negative
        } else {
            Sign::Positive
        };
        signed(sign, value.unsigned_abs())
    }

    /// The integer, where `i128` can hold it.
    pub fn to_i128(self) -> Option<i128> {
        match self.sign {
            Sign::Positive => i128::try_from(self.magnitude).ok(),
            Sign::Negative => 0_i128.checked_sub_unsigned(self.magnitude),
        }
    }
}
