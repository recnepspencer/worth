//! What a subtree of regions could hold: a conservative summary that sends
//! an image down only the paths that may read it.
use super::{corners, Extent, ImageAt, Lane, RowImage, RowRegion, RowRegions};
use worth_ptree::RegionLaw;

type Bounds = ([f64; 3], [f64; 3]);
const EVERYWHERE: Bounds = ([f64::NEG_INFINITY; 3], [f64::INFINITY; 3]);

/// Lanes, rank, keys and boxes any region below may read.
#[derive(Clone, Debug, PartialEq)]
pub struct RowCover {
    pub(crate) first: Lane,
    pub(crate) last: Lane,
    pub(crate) limit: u64,
    pub(crate) low: Vec<u8>,
    pub(crate) high: Option<Vec<u8>>,
    pub(crate) area: Option<Bounds>,
}

// Raw grid coordinates are signed. Index their closed first-axis span,
// leaving all three axes and encoding checks to the exact predicate.
fn grid_key([x, ..]: [i64; 3]) -> [u8; 8] {
    (x ^ i64::MIN).to_be_bytes()
}

/// The lowest and highest key and the box `extent` reads. A high end of
/// `None` is open.
fn span(extent: &Extent) -> (Vec<u8>, Option<Vec<u8>>, Option<Bounds>) {
    match extent {
        Extent::Gap(range) | Extent::First(range, ..) => {
            let (low, high) = range.envelope();
            (low, high, None)
        }
        Extent::Reduction(owner, key) => {
            let address = super::posting(*owner, key);
            (address.clone(), Some(address), None)
        }
        Extent::Keys(low, high) => (
            low.ordered_key().unwrap_or_default(),
            high.ordered_key(),
            None,
        ),
        Extent::Point(p) => {
            let key = p.ordered_key().unwrap_or_default();
            (key.clone(), Some(key), None)
        }
        Extent::Box(area, key) if !key.is_empty() => {
            (key.clone(), Some(key.clone()), Some(corners(*area)))
        }
        // An unkeyed box sorts by its first coordinate.
        Extent::Box(area, _) => {
            let bits = area.0.first().copied().unwrap_or_default();
            let ordered = worth_value::CanonicalF64::sort_rank_bits(bits);
            (ordered.to_be_bytes().to_vec(), None, Some(corners(*area)))
        }
        Extent::Grid(area) => (
            grid_key(area.min()).to_vec(),
            Some(grid_key(area.max()).to_vec()),
            Some(EVERYWHERE),
        ),
        Extent::Every(keys) | Extent::Any(keys) => {
            let ordered = keys.iter().filter_map(worth_value::Value::ordered_key);
            (
                ordered.clone().min().unwrap_or_default(),
                ordered.max(),
                None,
            )
        }
    }
}

impl RowCover {
    fn overlaps(&self, low: &[u8], high: &[u8]) -> bool {
        self.low.as_slice() <= high && self.high.as_deref().is_none_or(|last| last >= low)
    }

    /// Whether a region below may read `image`'s lane at its rank.
    pub(crate) fn reaches(&self, image: &RowImage) -> bool {
        self.first <= image.lane && image.lane <= self.last && image.rank <= self.limit
    }
}

impl RegionLaw for RowRegions {
    type Place = (Lane, Vec<u8>, u64);
    type Region = RowRegion;
    type Image = RowImage;
    type Cover = RowCover;

    fn place(region: &RowRegion) -> Self::Place {
        (region.lane, span(&region.extent).0, region.limit)
    }

    fn cover(region: &RowRegion) -> RowCover {
        let (low, high, area) = span(&region.extent);
        RowCover {
            first: region.lane,
            last: region.lane,
            limit: region.limit,
            low,
            high,
            area,
        }
    }

    fn join(a: &RowCover, b: &RowCover) -> RowCover {
        let area = match (a.area, b.area) {
            (Some((mut low, mut high)), Some((lo, hi))) => {
                for (x, y) in low.iter_mut().zip(lo) {
                    *x = x.min(y);
                }
                for (x, y) in high.iter_mut().zip(hi) {
                    *x = x.max(y);
                }
                Some((low, high))
            }
            (a, b) => a.or(b),
        };
        RowCover {
            first: a.first.min(b.first),
            last: a.last.max(b.last),
            limit: a.limit.max(b.limit),
            low: std::cmp::min(&a.low, &b.low).clone(),
            high: (a.high.as_ref().zip(b.high.as_ref())).map(|(x, y)| x.max(y).clone()),
            area,
        }
    }

    fn may_enter(image: &RowImage, cover: &RowCover) -> bool {
        cover.reaches(image)
            && match &image.at {
                ImageAt::Box(area) => {
                    let key = &image.spatial_key;
                    // A raw probe can also read the binned cover of an exact box.
                    cover.area == Some(EVERYWHERE)
                        || (key.is_empty() || cover.overlaps(key, key))
                            && cover.area.is_some_and(|q| {
                                let area = corners(*area);
                                worth_id::closed_extents_meet((&q.0, &q.1), (&area.0, &area.1))
                            })
                }
                ImageAt::Grid(area) => cover.overlaps(&grid_key(area.min()), &grid_key(area.max())),
                ImageAt::Interval(low, high) => cover.overlaps(low, high),
                ImageAt::Key(key) => cover.overlaps(key, key),
                ImageAt::Keys(keys) => keys.iter().any(|key| cover.overlaps(key, key)),
            }
    }

    fn holds(image: &RowImage, region: &RowRegion) -> bool {
        super::holds(image, region)
    }

    fn crosses(before: Option<&RowImage>, after: Option<&RowImage>, region: &RowRegion) -> bool {
        super::crosses(before, after, region)
    }
}
