//! A live predicate uses the same extents and exact row law as a probe.
//! A spatial aspect identifies its decoder and source fields, not the grid cell.
use crate::regions::{Extent, ImageAt, Lane, RowImage, RowRegion};
use crate::{Schema, WatchFootprint};
use worth_authz::FieldPolicy;
use worth_id::{EntityId, SchemaAspectId, TableId};
use worth_value::{KeyRange, Value};

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Selector {
    Keys {
        aspect: SchemaAspectId,
        field: u16,
        ranges: Vec<KeyRange>,
    },
    Area {
        aspect: SchemaAspectId,
        partition: Option<Vec<u8>>,
        corners: Box<([u64; 3], [u64; 3])>,
    },
}

/// The disclosed source of images shared by a group of destinations.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub enum SelectorSource {
    Key(SchemaAspectId, u16),
    Area(SchemaAspectId, bool),
}

impl Selector {
    /// Recheck the actual source policies at registration, including the
    /// partition only when the selector uses it.
    pub fn source(
        &self,
        schema: &Schema,
        table: TableId,
        watch: Option<&WatchFootprint>,
    ) -> Option<SelectorSource> {
        let open = |aspect, field: u16| {
            schema.aspect(aspect).is_ok_and(|decl| {
                decl.table() == table
                    && decl.policies().get(usize::from(field)) == Some(&FieldPolicy::Open)
                    && watch.is_none_or(|w| w.watches(table, aspect))
            })
        };
        match self {
            Self::Keys {
                aspect,
                field,
                ranges,
            } => ((1..=64).contains(&ranges.len()) && open(*aspect, *field))
                .then_some(SelectorSource::Key(*aspect, *field)),
            Self::Area {
                aspect, partition, ..
            } => {
                let decl = schema.aspect(*aspect).ok()?;
                decl.spatial_bounds()?;
                if !open(*decl.index_sources().first()?, 0)
                    || partition.is_some() && !open(decl.spatial_partition()?, 0)
                {
                    return None;
                }
                Some(SelectorSource::Area(*aspect, partition.is_some()))
            }
        }
    }

    pub fn regions(&self) -> Vec<RowRegion> {
        match self {
            Self::Keys { aspect, ranges, .. } => ranges
                .iter()
                .map(|r| RowRegion::whole(Lane::Global(*aspect), Extent::Gap(r.clone())))
                .collect(),
            Self::Area {
                aspect,
                partition,
                corners,
            } => vec![RowRegion::whole(
                Lane::Global(*aspect),
                Extent::Box(**corners, partition.clone().unwrap_or_default()),
            )],
        }
    }
}

impl SelectorSource {
    /// Only the caller's disclosed field accessor can supply images.
    pub fn image(
        self,
        schema: &Schema,
        row: EntityId,
        mut read: impl FnMut(SchemaAspectId, usize) -> Option<Value>,
    ) -> Option<RowImage> {
        let (aspect, at, spatial_key) = match self {
            Self::Key(aspect, field) => (
                aspect,
                ImageAt::Key(read(aspect, usize::from(field))?.ordered_key()?),
                Vec::new(),
            ),
            Self::Area(aspect, keyed) => {
                let decl = schema.aspect(aspect).ok()?;
                let value = read(*decl.index_sources().first()?, 0)?;
                let (low, high) = decl.spatial_bounds()?(&value, decl.spatial_axes()?)?;
                let key = if keyed {
                    read(decl.spatial_partition()?, 0)?.ordered_key()?
                } else {
                    Vec::new()
                };
                (
                    aspect,
                    ImageAt::Box((low.map(f64::to_bits), high.map(f64::to_bits))),
                    key,
                )
            }
        };
        Some(RowImage {
            changed: Default::default(),
            lane: Lane::Global(aspect),
            row,
            spatial_key,
            rank: 0,
            root: None,
            at,
        })
    }
}
