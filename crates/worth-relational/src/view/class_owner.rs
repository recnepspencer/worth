//! Co-disclosure membership as one disclosure projects it. A row the
//! audience may not see has no class owner on that side, whether it is
//! absent or hidden, so an owner never tells that a hidden row exists (S8).

use worth_authz::Disclosure;
use worth_id::EntityId;

use super::walks::Disclosed;
use super::ReadView;
use crate::rows::RowSpace;
use crate::schema::{EdgeDirection, Schema};
use crate::walks::{adjacent, Adjacency};
use crate::Error;

/// The immediate co-disclosure owner of a visible row.
#[must_use]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClassOwner {
    /// The row is its class's owner.
    Root(EntityId),
    /// The row is a child of this visible owner.
    OwnedBy(EntityId),
    /// A visible row outside all classes.
    Unclassed,
    /// A visible child whose owner this disclosure does not show.
    Undisclosed,
}

/// `entity`'s class owner on `rows` under `disclosure`, or `None` when the
/// audience does not see `entity` there. Snapshot, live and merge-preview
/// changes all attribute owners through this one resolver.
pub(crate) fn disclosed_owner(
    schema: &Schema,
    rows: &RowSpace,
    disclosure: &Disclosure<'_>,
    entity: EntityId,
) -> Result<Option<ClassOwner>, Error> {
    let mut reader = Disclosed::over(rows, disclosure);
    if !reader.admits(entity)? {
        return Ok(None);
    }
    let classes = schema.classes();
    Ok(Some(match classes.child(entity.table()) {
        // A class's `via` is its child's only relation out to an owner,
        // at most one per child; adjacency shows it only when both ends are.
        Some(class) => {
            let owners = adjacent(&mut reader, (class.via, EdgeDirection::Out), entity, 1)?;
            match owners.steps().first() {
                Some(&(_, owner)) => ClassOwner::OwnedBy(owner),
                None => ClassOwner::Undisclosed,
            }
        }
        None if classes.class_of(entity.table()).is_some() => ClassOwner::Root(entity),
        None => ClassOwner::Unclassed,
    }))
}

impl ReadView {
    /// The class owner of each of `entities` as this view discloses it, in
    /// order, under one disclosure; `None` where an entity is absent or
    /// hidden.
    pub fn class_owners(&self, entities: &[EntityId]) -> Result<Vec<Option<ClassOwner>>, Error> {
        self.disclose(|disclosure| {
            (entities.iter())
                .map(|&entity| disclosed_owner(&self.schema, self.rows(), disclosure, entity))
                .collect()
        })
    }
}
