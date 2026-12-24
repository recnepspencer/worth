//! The paths a rule or a gate reads along, lowered hop for hop, and the
//! rows they reach as a check reads them. A rule reads a reached row whole;
//! a gate reads only what its owner declared a public projection, and the
//! spine loads nothing else of it.

use std::collections::BTreeMap;

use worth_id::{SchemaAspectId, TableId};
use worth_query_decl::{FieldDecl, FollowDecl, FollowDirection, StoredRow};
use worth_relational::{FollowHop, InvariantFollow, ScopedRow, WalkDirection};

// A path the declaration admits is one the spine decides.
const _: () = assert!(worth_query_decl::MAX_FOLLOW_HOPS == worth_relational::MAX_FOLLOW_HOPS);

use super::{EntityLayout, FieldSlot};
use crate::Error;

/// The rows at the end of one path.
pub(super) struct Reached {
    layout: EntityLayout,
    projected: bool,
}

/// A check's subject, then the rows of each path it follows, in the order
/// each row carries its neighbours.
pub(super) struct Reading {
    pub(super) layout: EntityLayout,
    followed: Vec<Reached>,
}

impl Reached {
    /// Each field's slot, with whether the check reads it.
    fn slots(&self) -> impl Iterator<Item = (&FieldSlot, bool)> {
        let read = |field: &FieldDecl| !self.projected || field.is_public_projection();
        (self.layout.slots.iter()).zip(self.layout.fields.iter().map(read))
    }

    fn reads(&self) -> Vec<SchemaAspectId> {
        self.slots()
            .filter_map(|(slot, read)| read.then_some(slot.aspect))
            .collect()
    }

    /// One slot per declared field, an unread one absent.
    fn stored(&self, row: &ScopedRow) -> Result<StoredRow, Error> {
        let mut cells = row.aspects.iter();
        let mut values = Vec::with_capacity(self.layout.slots.len());
        for (slot, read) in self.slots() {
            values.push(match read {
                true => {
                    let cell = cells.next().and_then(Option::as_deref);
                    slot.value(cell.unwrap_or_default())?
                }
                false => None,
            });
        }
        Ok(StoredRow::new(row.entity, row.scope, values))
    }
}

impl Reading {
    /// `follows` of the check `name` over rows of `layout`, each relation by
    /// the kind `kinds` lowered it to, as the spine walks them. Reached rows
    /// are read whole, or when `projected` only as their owner released them.
    pub(super) fn lower(
        (name, layout): (&'static str, &EntityLayout),
        follows: &[FollowDecl],
        (kinds, layouts): (
            &BTreeMap<&'static str, u32>,
            &BTreeMap<TableId, EntityLayout>,
        ),
        projected: bool,
    ) -> Result<(Self, Vec<InvariantFollow>), Error> {
        let reached = |table| {
            layouts.get(&table).ok_or(Error::unsupported(
                name,
                "an invariant follows relations into branch rows only",
            ))
        };
        let (mut followed, mut lowered) = (Vec::new(), Vec::new());
        for follow in follows {
            let mut hops = Vec::with_capacity(follow.depth());
            for hop in follow.hops() {
                hops.push(FollowHop {
                    relation: *(kinds.get(hop.relation())).ok_or(Error::Undeclared {
                        name: hop.relation(),
                    })?,
                    direction: match hop.direction() {
                        FollowDirection::Targets => WalkDirection::Out,
                        FollowDirection::Sources => WalkDirection::In,
                    },
                    table: reached(hop.neighbor_table())?.table,
                });
            }
            let end = Reached {
                layout: reached(follow.neighbor_table())?.clone(),
                projected,
            };
            lowered.push(InvariantFollow {
                hops,
                reads: end.reads(),
            });
            followed.push(end);
        }
        let reading = Self {
            layout: layout.clone(),
            followed,
        };
        Ok((reading, lowered))
    }

    /// One row of the scope with what it reaches, each read through its own
    /// layout.
    pub(super) fn subject(&self, row: &ScopedRow) -> Result<StoredRow, Error> {
        let mut neighbors = Vec::with_capacity(row.neighbors.len());
        for (end, reached) in self.followed.iter().zip(&row.neighbors) {
            let reached = reached.iter().map(|neighbor| end.stored(neighbor));
            neighbors.push(reached.collect::<Result<Vec<_>, Error>>()?);
        }
        Ok(super::lookups::subject(&self.layout, row)?.with_neighbors(neighbors))
    }
}
