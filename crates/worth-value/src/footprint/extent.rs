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

type Axis = [u64; 4];

/// Closed ordered coordinates. A spatial lane's fourth axis is its scope:
/// one point per scope, or every scope when unscoped.
#[derive(Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord)]
// v2-guard: plain-data
pub struct Bounds {
    pub low: Axis,
    pub high: Axis,
}
impl Bounds {
    pub(super) fn spatial(scope: Option<u64>, min: [f64; 3], max: [f64; 3]) -> Self {
        let [a, b, c] = min.map(ordered);
        let [x, y, z] = max.map(ordered);
        let (s, t) = scope.map_or((0, u64::MAX), |s| (s, s));
        Self {
            low: [a, b, c, s],
            high: [x, y, z, t],
        }
    }

    pub fn meets(self, other: Self) -> bool {
        self.low.iter().zip(other.high).all(|(&a, b)| a <= b)
            && other.low.iter().zip(self.high).all(|(&a, b)| a <= b)
    }
}

fn ordered(x: f64) -> u64 {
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
        let mut boxes = [].as_slice();
        let mut within = None;
        let extent = match self.extent() {
            Footprint::All => Some((Lane::Barrier, Bounds::default())),
            Footprint::Keys(values) => {
                keys = values;
                None
            }
            Footprint::Interval { low, high } => Some((
                Lane::Interval,
                Bounds {
                    low: [signed(*low), 0, 0, 0],
                    high: [signed(*high), 0, 0, 0],
                },
            )),
            Footprint::SpatialBox3D { scope, min, max } => {
                Some((Lane::Spatial, Bounds::spatial(*scope, *min, *max)))
            }
            Footprint::SpatialBoxes3D {
                scope,
                boxes: regions,
            } => {
                boxes = regions;
                within = *scope;
                None
            }
        };
        extent
            .into_iter()
            .chain(keys.iter().map(|&k| (Lane::Key(k), Bounds::default())))
            .chain(
                boxes
                    .iter()
                    .map(move |&(min, max)| (Lane::Spatial, Bounds::spatial(within, min, max))),
            )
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
        if let Footprint::Keys(a) = self.extent() {
            let Footprint::Keys(b) = prior.extent() else {
                return false;
            };
            let keys = a.iter().collect::<BTreeSet<_>>();
            return b.iter().any(|k| keys.contains(k));
        }
        !matches!(prior.extent(), Footprint::Keys(_))
            && self
                .lanes()
                .any(|(a, x)| prior.lanes().any(|(b, y)| a == b && x.meets(y)))
    }
}
