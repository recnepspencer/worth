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

/// The lowest and highest key and the box `extent` reads. A high end of
/// `None` is open.
fn span(extent: &Extent) -> (Vec<u8>, Option<Vec<u8>>, Option<Bounds>) {
    match extent {
        Extent::Gap(range) | Extent::First(range, ..) => {
            let (low, high) = range.envelope();
            (low, high, None)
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
            let ordered = if bits >> 63 == 0 {
                bits ^ (1 << 63)
            } else {
                !bits
            };
            (ordered.to_be_bytes().to_vec(), None, Some(corners(*area)))
        }
        Extent::Every(_) | Extent::Any(_) | Extent::Grid(_) => (Vec::new(), None, Some(EVERYWHERE)),
    }
}

impl RowCover {
    fn overlaps(&self, low: &Vec<u8>, high: &Vec<u8>) -> bool {
        &self.low <= high && self.high.as_ref().is_none_or(|last| last >= low)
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
                    (key.is_empty() || cover.overlaps(key, key))
                        && cover.area.is_some_and(|q| {
                            let area = corners(*area);
                            worth_id::closed_extents_meet((&q.0, &q.1), (&area.0, &area.1))
                        })
                }
                // Only a raw grid probe reads one, and it is never indexed.
                ImageAt::Grid(_) => cover.area.is_some(),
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
