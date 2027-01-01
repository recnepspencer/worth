//! Both images of every row a change moved, per index and lane. This only
//! says where rows were posted. The region law decides whom that reaches.
use super::projection::{index_images, IndexImage};
use super::settlement::{field, position};
use super::{aabb_of, interval, interval_of, keys_of, IndexSet, IndexedChange};
use crate::pages::Pages;
use crate::regions::{ImageAt, Lane, RowCrossing, RowImage};
use crate::rows::{source_record, RowChange, RowSpace};
use crate::schema::{IndexDecl, Schema};
use crate::Error;
use std::collections::BTreeSet;
use worth_id::{EntityId, SchemaAspectId};
use worth_ptree::Crossing;
use worth_value::Value;

/// A row's place in an index before any lane shows it.
#[derive(Clone, Debug, Eq, PartialEq)]
struct Posted {
    spatial_key: Vec<u8>,
    rank: u64,
    root: Option<EntityId>,
    at: ImageAt,
}

impl Posted {
    fn shown(self, lane: Lane, row: EntityId) -> RowImage {
        RowImage {
            changed: Default::default(),
            lane,
            row,
            spatial_key: self.spatial_key,
            rank: self.rank,
            root: self.root,
            at: self.at,
        }
    }

    fn pair(
        schema: &Schema,
        rows: (&RowSpace, &RowSpace),
        id: EntityId,
        decl: IndexDecl,
    ) -> Result<[Option<Self>; 2], Error> {
        let index = schema.aspect(decl.aspect())?;
        let [before, after] =
            index_images(schema, index, id, [rows.0.pages(), rows.1.pages()], |a| {
                Ok([field(rows.0, id, a)?, field(rows.1, id, a)?])
            })?;
        Ok([
            Self::read(schema, rows.0, id, decl, before)?,
            Self::read(schema, rows.1, id, decl, after)?,
        ])
    }

    fn read(
        schema: &Schema,
        rows: &RowSpace,
        id: EntityId,
        decl: IndexDecl,
        image: IndexImage,
    ) -> Result<Option<Self>, Error> {
        // Only the indexed fields load: a spilled sibling is never read.
        let Some(cell) = image.cell else {
            return Ok(None);
        };
        let slot = |at| {
            cell.slot(at)
                .map(|s| s.materialize(rows.pages()))
                .transpose()
        };
        let post = match decl {
            IndexDecl::Interval { low, high, .. } if cell.cold() => slot(low)?
                .zip(slot(high)?)
                .and_then(|(a, b)| interval(&a, &b))
                .map(|(low, high)| Self::new(ImageAt::Interval(low, high))),
            IndexDecl::Ordered { field, .. } if cell.cold() => slot(field)?
                .and_then(|value| value.ordered_key())
                .map(|key| Self::new(ImageAt::Key(key))),
            IndexDecl::Spatial { .. }
            | IndexDecl::Reduction { .. }
            | IndexDecl::Ordered { .. }
            | IndexDecl::Multikey { .. }
            | IndexDecl::Interval { .. } => Self::from_fields(
                schema,
                &decl,
                &cell.materialize(rows.pages())?,
                image.area,
                rows.pages(),
            )?,
            IndexDecl::Text { .. } => None,
        };
        let Some(mut post) = post else {
            return Ok(None);
        };
        (post.rank, post.root) = position(schema, rows, id)?;
        Ok(Some(post))
    }

    fn new(at: ImageAt) -> Self {
        Self {
            spatial_key: Vec::new(),
            rank: 0,
            root: None,
            at,
        }
    }

    /// Exact spatial images carry the same partition key as the live grid.
    fn from_fields(
        schema: &Schema,
        decl: &IndexDecl,
        fields: &[Value],
        area: Option<([f64; 3], [f64; 3])>,
        pages: &Pages,
    ) -> Result<Option<Self>, Error> {
        let at = match *decl {
            IndexDecl::Multikey { .. } => {
                let keys = keys_of(&IndexSet::row_keys(schema, decl, fields, pages)?);
                Some(ImageAt::Keys(keys))
            }
            IndexDecl::Interval { low, high, .. } => {
                interval_of(fields, low, high).map(|(low, high)| ImageAt::Interval(low, high))
            }
            IndexDecl::Ordered { field, .. } => fields
                .get(field)
                .and_then(Value::ordered_key)
                .map(ImageAt::Key),
            IndexDecl::Spatial { aspect } => {
                let index = schema.aspect(aspect)?;
                if index.spatial_bounds().is_none() {
                    Some(ImageAt::Grid(aabb_of(fields)?))
                } else {
                    let (low, high) = area.ok_or(Error::Schema("missing spatial index source"))?;
                    let mut post = Self::new(ImageAt::Box((
                        low.map(f64::to_bits),
                        high.map(f64::to_bits),
                    )));
                    if index.spatial_partition().is_some() {
                        post.spatial_key = super::spatial::partition(fields)?;
                    }
                    return Ok(Some(post));
                }
            }
            IndexDecl::Reduction { aspect, .. } => {
                let (owner, key) = schema.reduction(aspect)?.address(fields)?;
                Some(ImageAt::Key(crate::regions::posting(owner, &key)))
            }
            IndexDecl::Text { .. } => None,
        };
        Ok(at.map(Self::new))
    }
}

/// One row's crossings: the whole index always, and an owner-scoped index
/// each partition the row was or is in. A lane that shows no move has none.
fn lanes(
    (aspect, row): (SchemaAspectId, EntityId),
    owners: [Option<EntityId>; 2],
    [before, after]: [Option<Posted>; 2],
    into: &mut Vec<RowCrossing>,
) {
    let mut cross = |lane, before: Option<Posted>, after: Option<Posted>| {
        if before != after {
            into.push(Crossing {
                before: before.map(|image| image.shown(lane, row)),
                after: after.map(|image| image.shown(lane, row)),
            });
        }
    };
    match owners {
        [Some(old), Some(new)] if old == new => {
            cross(Lane::Owner(aspect, new), before.clone(), after.clone());
        }
        [old, new] => {
            if let Some(owner) = old {
                cross(Lane::Owner(aspect, owner), before.clone(), None);
            }
            if let Some(owner) = new {
                cross(Lane::Owner(aspect, owner), None, after.clone());
            }
        }
    }
    cross(Lane::Global(aspect), before, after);
}

/// Both images of each row `changes` moved, per index and lane.
pub(crate) fn crossings(
    schema: &Schema,
    rows: (&RowSpace, &RowSpace),
    changes: &[&RowChange],
    inherited: &[EntityId],
) -> Result<Vec<RowCrossing>, Error> {
    let mut found = Vec::new();
    for &decl in schema.indexes().iter().filter(|decl| decl.probeable()) {
        let aspect = decl.aspect();
        let index = schema.aspect(aspect)?;
        let via = schema.index_owner(aspect);
        let rank = schema.rank_field(index.table());
        let relevant = |a| {
            Some(a) == rank
                || schema
                    .prefix_indexes(a)
                    .is_some_and(|indexes| indexes.contains(&aspect))
        };
        let moved: BTreeSet<_> = changes
            .iter()
            .map(|change| change.key)
            .filter(|key| {
                key.entity().table() == index.table()
                    && (*key == source_record(key.entity())
                        || key.bundled() && relevant(key.aspect()))
            })
            .map(|key| key.entity())
            .chain(
                inherited
                    .iter()
                    .copied()
                    .filter(|id| id.table() == index.table()),
            )
            .collect();
        for id in moved {
            let owner = |rows| -> Result<_, Error> {
                let Some(via) = via else { return Ok(None) };
                Ok(field(rows, id, via)?.as_ref().and_then(crate::rows::named))
            };
            if matches!(decl, IndexDecl::Reduction { .. }) {
                // A changed contribution at a stationary address still crosses the fold.
                let [old, new] = Posted::pair(schema, rows, id, decl)?;
                lanes((aspect, id), [None, None], [old, None], &mut found);
                lanes((aspect, id), [None, None], [None, new], &mut found);
                continue;
            }
            lanes(
                (aspect, id),
                [owner(rows.0)?, owner(rows.1)?],
                Posted::pair(schema, rows, id, decl)?,
                &mut found,
            );
        }
    }
    Ok(found)
}

/// Both images of one row an accepted stage of a draft changed. `boxes` are
/// the exact bounds of a box index before and after. No rank limits the
/// probes of a draft, so its images carry none.
pub(crate) fn stage_crossings(
    schema: &Schema,
    change: &IndexedChange<'_>,
    boxes: [Option<([f64; 3], [f64; 3])>; 2],
    pages: &crate::pages::Pages,
    into: &mut Vec<RowCrossing>,
) -> Result<(), Error> {
    let aspect = change.key.aspect();
    for (_, decl) in schema.index_slots(aspect) {
        let mut images = [None, None];
        for ((image, fields), area) in images
            .iter_mut()
            .zip([change.before, change.after])
            .zip(boxes)
        {
            let Some(fields) = fields else { continue };
            *image = Posted::from_fields(schema, decl, fields, area, pages)?;
        }
        if matches!(decl, IndexDecl::Reduction { .. }) {
            let [old, new] = images;
            lanes(
                (aspect, change.key.entity()),
                [None, None],
                [old, None],
                into,
            );
            lanes(
                (aspect, change.key.entity()),
                [None, None],
                [None, new],
                into,
            );
        } else {
            lanes((aspect, change.key.entity()), change.owners, images, into);
        }
    }
    Ok(())
}

/// A projected column can change without moving the posting. Produce both
/// images even for stationary boxes, but only for indexes with readers.
pub(crate) fn reading_crossings(
    schema: &Schema,
    rows: (&RowSpace, &RowSpace),
    changes: &[RowChange],
    aspects: impl Iterator<Item = SchemaAspectId>,
) -> Result<Vec<RowCrossing>, Error> {
    let mut changed = std::collections::BTreeMap::<EntityId, BTreeSet<_>>::new();
    for change in changes {
        changed
            .entry(change.key.entity())
            .or_default()
            .insert(change.key.aspect());
    }
    let mut found = Vec::new();
    for aspect in aspects {
        let index = schema.aspect(aspect)?;
        for (&id, columns) in &changed {
            if id.table() != index.table() {
                continue;
            }
            if schema.measured(aspect) {
                let decl = *schema
                    .indexes()
                    .get(schema.group_slot(aspect)?)
                    .ok_or(Error::Schema("missing group index"))?;
                // A value or disclosure change at a stationary address crosses too.
                let [old, new] = Posted::pair(schema, rows, id, decl)?;
                lanes((aspect, id), [None, None], [old, None], &mut found);
                lanes((aspect, id), [None, None], [None, new], &mut found);
                continue;
            }
            let [before, after] = Posted::pair(schema, rows, id, IndexDecl::Spatial { aspect })?
                .map(|post| {
                    post.map(|post| {
                        let mut image = post.shown(Lane::Global(aspect), id);
                        image.changed = columns.clone();
                        image
                    })
                });
            if before.is_some() || after.is_some() {
                found.push(Crossing { before, after });
            }
        }
    }
    Ok(found)
}
