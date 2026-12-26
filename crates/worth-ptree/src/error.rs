//! The one way a tree helper refuses.

use std::fmt;

/// Why a key could not be placed in an index built on the tree, or a node
/// decoded from a page was refused.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Error {
    /// A box corner lies outside the coordinates the spatial grid covers.
    CoordinateOutOfRange { coordinate: i64 },
    /// A box's minimum corner exceeds its maximum on some axis.
    InvertedBox,
    /// A box in the other grid encoding than its index holds: integer
    /// coordinates and binary64 bins have no common order.
    MixedEncoding,
    /// An interval's lower bound exceeds its upper bound.
    InvertedInterval,
    /// A decoded node is empty, wider than a node can be, out of key order,
    /// or links an empty child or more entries than a count can hold.
    MalformedNode,
}

impl fmt::Display for Error {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::CoordinateOutOfRange { coordinate } => write!(
                formatter,
                "coordinate {coordinate} is outside the box’s grid encoding; use integer coordinates in -2^30..2^30 or quantize finite bounds",
            ),
            Self::InvertedBox => formatter
                .write_str("a box's minimum corner exceeds its maximum; pass the corners in order"),
            Self::MixedEncoding => formatter.write_str(
                "a spatial index holds one grid encoding; use integer boxes or quantized bounds, as it was built",
            ),
            Self::InvertedInterval => formatter
                .write_str("an interval's lower bound exceeds its upper bound; pass the bounds in order"),
            Self::MalformedNode => formatter.write_str(
                "a decoded node is empty, wider than 32, out of key order or links an empty child; the page does not hold a tree node",
            ),
        }
    }
}

impl std::error::Error for Error {}
