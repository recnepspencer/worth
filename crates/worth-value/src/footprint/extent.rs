//! One ordered coordinate representation for batch and point comparisons.
use super::{EntityId, Footprint, RankedFootprint};
use std::collections::BTreeSet;

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Lane {
    Population,
    Barrier,
    Key(u64),
    Reader(EntityId),
    Interval,
    Spatial,
    /// An emitted member a reader names. Only resolution looks it up.
    Member(EntityId),
}

type Axis = [u64; 3];

#[derive(Clone, Copy, Default, PartialEq)]
// v2-guard: plain-data
pub struct Bounds {
    pub low: Axis,
    pub high: Axis,
}
impl Bounds {
    pub fn meets(self, other: Self) -> bool {
        self.low.iter().zip(other.high).all(|(&a, b)| a <= b)
            && other.low.iter().zip(self.high).all(|(&a, b)| a <= b)
    }
}

pub(super) fn ordered(x: f64) -> u64 {
    let bits = (x + 0.0).to_bits();
    if bits >> 63 == 0 {
        bits ^ (1 << 63)
    } else {
        !bits
    }
}
pub(super) fn signed(x: i64) -> u64 {
    x.cast_unsigned() ^ (1 << 63)
}

impl RankedFootprint {
    /// Normalized closed extents shared by point checks and the reverse index.
    pub fn lanes(&self) -> impl Iterator<Item = (Lane, Bounds)> + '_ {
        let mut keys: &[u64] = &[];
        let extent = match self.extent() {
            Footprint::All => Some((Lane::Barrier, Bounds::default())),
            Footprint::Keys(values) => {
                keys = values;
                None
            }
            Footprint::Interval { low, high } => Some((
                Lane::Interval,
                Bounds {
                    low: [signed(*low), 0, 0],
                    high: [signed(*high), 0, 0],
                },
            )),
            Footprint::SpatialBox3D { min, max } => Some((
                Lane::Spatial,
                Bounds {
                    low: min.map(ordered),
                    high: max.map(ordered),
                },
            )),
        };
        extent
            .into_iter()
            .chain(keys.iter().map(|&k| (Lane::Key(k), Bounds::default())))
    }

    /// Does this declaration justify a read from an earlier root?
    pub fn covers(&self, writer: EntityId, prior: &Self) -> bool {
        if self.unresolved()
            || self.roots().any(|root| root == writer)
            || matches!(self.extent(), Footprint::All)
            || matches!(prior.extent(), Footprint::All)
        {
            return true;
        }
        if let (Footprint::Keys(a), Footprint::Keys(b)) = (self.extent(), prior.extent()) {
            let keys = a.iter().collect::<BTreeSet<_>>();
            return b.iter().any(|k| keys.contains(k));
        }
        self.lanes()
            .zip(prior.lanes())
            .any(|((a, x), (b, y))| a == b && x.meets(y))
    }
}
