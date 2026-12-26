//! A finite binary64's unsigned magnitude bits increase with its absolute
//! value. Negating the rank below zero makes both zeros coincide. Each bin
//! covers 2048 adjacent ranks including its lower endpoint. Inclusive bin
//! ranges therefore cover both endpoints even at exponent transitions.

use super::{Aabb, Error, OFFSET, TOP_LEVEL};

const CENTER: i64 = 1 << 52;
const FIRST: i64 = 1 << 41;
const LAST: i64 = 2 * CENTER - FIRST - 1;

fn bin(value: f64) -> i64 {
    let magnitude = value.abs().to_bits().cast_signed();
    let rank = if value < 0.0 { -magnitude } else { magnitude };
    CENTER + (rank >> 11)
}

impl Aabb {
    /// Closed cover for a floating point box. Validate before coarsening so
    /// an inversion inside a single bin cannot disappear.
    pub fn quantize(min: [f64; 3], max: [f64; 3]) -> Option<Self> {
        min.into_iter()
            .zip(max)
            .all(|(lo, hi)| lo.is_finite() && hi.is_finite() && lo <= hi)
            .then(|| Self {
                min: min.map(bin),
                max: max.map(bin),
            })
    }

    /// All six coordinates must use the same encoding. The disjoint ranges
    /// let old pages, projections and watches retain their existing bytes.
    pub(super) fn validate(&self) -> Result<(), Error> {
        let range = if self.quantized() {
            FIRST..=LAST
        } else {
            -OFFSET..=OFFSET - 1
        };
        for coordinate in self.min.into_iter().chain(self.max) {
            if !range.contains(&coordinate) {
                return Err(Error::CoordinateOutOfRange { coordinate });
            }
        }
        Ok(())
    }

    pub(super) fn quantized(&self) -> bool {
        self.min[0] >= FIRST
    }

    /// v14 host projections rounded outwards and saturated at ±(2^30-1).
    /// A saturated outer bound must include the entire tail. Keep integer
    /// pairs unchanged, including their original removal keys.
    fn promoted(self) -> Self {
        if self.quantized() {
            return self;
        }
        let integer = |x| f64::from(i32::try_from(x).unwrap_or_default());
        Self {
            min: self.min.map(|x| {
                if x <= 1 - OFFSET {
                    FIRST
                } else {
                    bin(integer(x))
                }
            }),
            max: self.max.map(|x| {
                if x >= OFFSET - 1 {
                    LAST
                } else {
                    bin(integer(x))
                }
            }),
        }
    }

    pub(super) fn comparable(self, other: Self) -> (Self, Self) {
        if self.quantized() == other.quantized() {
            (self, other)
        } else {
            (self.promoted(), other.promoted())
        }
    }

    pub(super) fn bin_level(extent: u64) -> u8 {
        // Reserve levels 0..=21 for the original integer keys.
        // Group eight adjacent dyadic sizes so nearby equal-width boxes
        // stay together across binary64 exponent boundaries.
        let shift = u8::try_from(extent.next_power_of_two().ilog2()).unwrap_or_default();
        TOP_LEVEL + 1 + shift.div_ceil(8)
    }
}
