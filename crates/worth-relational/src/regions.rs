//! Which rows a predicate reads, and whether a changed row can change its
//! answer. Producers, ordered edits and publication ask the same exact law.
//! A region names the lane its probe was answered from, so an owner's
//! partition and the whole index never answer for each other.
use std::collections::BTreeSet;
use worth_id::{EntityId, SchemaAspectId};
use worth_ptree::{Aabb, Crossing};
use worth_schema::{IndexQuery, KeyProbe};
use worth_value::{KeyRange, Value};

mod cover;
pub(crate) use cover::RowCover;

/// The part of an index one probe reads.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum Lane {
    /// One owner's partition of an owner-scoped index.
    Owner(SchemaAspectId, EntityId),
    /// The whole index. Every index has one.
    Global(SchemaAspectId),
}

impl Lane {
    /// The lane of a probe that names `owner`, or none for the whole index.
    pub(crate) fn of(aspect: SchemaAspectId, owner: Option<EntityId>) -> Self {
        owner.map_or(Self::Global(aspect), |owner| Self::Owner(aspect, owner))
    }

    pub(crate) fn aspect(self) -> SchemaAspectId {
        match self {
            Self::Owner(aspect, _) | Self::Global(aspect) => aspect,
        }
    }
}

/// The bits of a box's closed corners: exact, signed zero included.
pub(crate) type CornerBits = ([u64; 3], [u64; 3]);

pub(crate) fn corners((lo, hi): CornerBits) -> ([f64; 3], [f64; 3]) {
    (lo.map(f64::from_bits), hi.map(f64::from_bits))
}

/// Where an index posts a row.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) enum ImageAt {
    Box(CornerBits),
    /// An authored integer box.
    Grid(Aabb),
    Interval(Vec<u8>, Vec<u8>),
    Key(Vec<u8>),
    Keys(BTreeSet<Vec<u8>>),
}

/// One changed row as one lane of an index showed it.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RowImage {
    pub(crate) changed: BTreeSet<SchemaAspectId>,
    pub(crate) lane: Lane,
    /// Decides ties at the winning key of a first-key region.
    pub(crate) row: EntityId,
    pub(crate) spatial_key: Vec<u8>,
    pub(crate) rank: u64,
    pub(crate) root: Option<EntityId>,
    pub(crate) at: ImageAt,
}

pub(crate) fn posting(owner: EntityId, key: &[u8]) -> Vec<u8> {
    let mut bytes = owner.to_le_bytes().to_vec();
    bytes.extend_from_slice(key);
    bytes
}

/// The exact set of index entries a probe asked for.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) enum Extent {
    Keys(Value, Value),
    Point(Value),
    Gap(KeyRange),
    /// A complete settled prefix, including an empty key.
    Reduction(EntityId, Vec<u8>),
    /// Boxed, since a watched range holds no answer.
    First(KeyRange, bool, Option<Box<(Vec<u8>, EntityId)>>),
    /// Exact corners inside one partition key, empty for an unkeyed grid.
    Box(CornerBits, Vec<u8>),
    /// A row under every key, or any of them. Only ordered edits ask.
    Every(Vec<Value>),
    Any(Vec<Value>),
    /// A raw grid probe, whose answer is the coarse one.
    Grid(Aabb),
}

/// What a probe asked for: lane, rank limit, predecessor and exact extent.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RowRegion {
    pub(crate) projected: crate::FieldSelection,
    pub(crate) lane: Lane,
    pub(crate) limit: u64,
    /// Boxed, since few probes name one and a watched region never does.
    pub(crate) predecessor: Option<Box<EntityId>>,
    pub(crate) extent: Extent,
}

impl RowRegion {
    /// Everything `extent` covers in `lane`, whatever its rank.
    pub(crate) fn whole(lane: Lane, extent: Extent) -> Self {
        Self {
            projected: crate::FieldSelection::Fields(Default::default()),
            lane,
            limit: u64::MAX,
            predecessor: None,
            extent,
        }
    }
}

/// The region law of the relational indexes.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum RowRegions {}

pub(crate) type RowCrossing = Crossing<RowRegions>;

/// The rank of a row a probe limited to `limit` and `predecessor` may see.
pub(crate) fn in_scope(
    (rank, root): (u64, Option<EntityId>),
    limit: u64,
    predecessor: Option<EntityId>,
) -> Option<u64> {
    (rank <= limit && predecessor.is_none_or(|p| Some(p) == root)).then_some(rank)
}

/// Whether `image` lies in the part of the index `region` was limited to.
pub(crate) fn in_reach(image: &RowImage, region: &RowRegion) -> bool {
    image.lane == region.lane
        && in_scope(
            (image.rank, image.root),
            region.limit,
            region.predecessor.as_deref().copied(),
        )
        .is_some()
}

pub(crate) fn holds(image: &RowImage, region: &RowRegion) -> bool {
    in_reach(image, region)
        && match (&image.at, &region.extent) {
            (ImageAt::Box(area), Extent::Box(asked, key)) => IndexQuery::overlaps(
                (&image.spatial_key, &corners(*area)),
                (key, &corners(*asked)),
            ),
            (ImageAt::Box((low, high)), Extent::Grid(asked)) => {
                let (low, high) = corners((*low, *high));
                Aabb::quantize(low, high).is_some_and(|cover| cover.intersects(asked))
            }
            (ImageAt::Grid(area), Extent::Grid(asked)) => area.intersects(asked),
            (ImageAt::Interval(low, high), Extent::Point(p)) => IndexQuery::stabs(p, low, high),
            (ImageAt::Keys(keys), Extent::Keys(low, high)) => {
                KeyProbe::Range(low, high).matcher()(keys)
            }
            (ImageAt::Keys(keys), Extent::Every(asked)) => KeyProbe::All(asked).matcher()(keys),
            (ImageAt::Keys(keys), Extent::Any(asked)) => KeyProbe::Any(asked).matcher()(keys),
            (ImageAt::Key(post), Extent::Reduction(owner, key)) => {
                post.strip_prefix(owner.to_le_bytes().as_slice()) == Some(key.as_slice())
            }
            (ImageAt::Key(key), Extent::Gap(range)) => range.contains(key),
            (ImageAt::Key(key), Extent::First(range, _, hit)) => {
                // A later row at the winning key is not the answer.
                range.contains(key)
                    && !hit
                        .as_deref()
                        .is_some_and(|(won, winner)| key == won && image.row > *winner)
            }
            (
                ImageAt::Box(_)
                | ImageAt::Grid(_)
                | ImageAt::Interval(..)
                | ImageAt::Key(_)
                | ImageAt::Keys(_),
                Extent::Keys(..)
                | Extent::Point(_)
                | Extent::Reduction(..)
                | Extent::Gap(_)
                | Extent::First(..)
                | Extent::Box(..)
                | Extent::Every(_)
                | Extent::Any(_)
                | Extent::Grid(_),
            ) => false,
        }
}

/// A probe records which rows it found, their ranks and, on an ordered
/// index, their keys. Another change inside the region leaves it equal.
pub(crate) fn crosses(
    before: Option<&RowImage>,
    after: Option<&RowImage>,
    region: &RowRegion,
) -> bool {
    let held = |image: &&RowImage| holds(image, region);
    match (before.filter(held), after.filter(held)) {
        (None, None) => false,
        (Some(old), Some(new)) => {
            (match &region.projected {
                crate::FieldSelection::Whole => !new.changed.is_empty(),
                crate::FieldSelection::Fields(fields) => !new.changed.is_disjoint(fields),
            }) || old.rank != new.rank
                || matches!(old.at, ImageAt::Key(_)) && old.at != new.at
        }
        (Some(_), None) | (None, Some(_)) => true,
    }
}
