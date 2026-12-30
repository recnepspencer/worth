//! Disclosed row and edge differences between snapshots. Live change
//! streams use the same row classification.

use std::collections::BTreeMap;
use std::ops::ControlFlow;

use worth_id::{EntityId, SchemaAspectId};
use worth_query_decl::FieldId;
use worth_relational::{
    AspectChange, ClassOwner, EdgeChangeKind, LandedOwner, ReadView, RowDiff, PRESENCE,
};

use crate::home::Core;
use crate::{Error, PinnedSnapshot, PreviewSnapshot};

/// How one row changed.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ChangeKind {
    Inserted,
    /// Changed fields in declaration order. An endpoint-only change of
    /// an identified edge has no changed payload fields.
    Updated {
        fields: Vec<FieldId>,
    },
    Removed,
}

/// One program row that changed. Each owner is the row's class owner in
/// that side's disclosed projection: snapshot and live differences resolve
/// it on their two pins, a merge preview on its target before and after.
// v2-guard: plain-data
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RowChange {
    pub entity: EntityId,
    /// The declared entity the row belongs to.
    pub row: &'static str,
    pub kind: ChangeKind,
    /// The class owner on the earlier side; `None` where the row is absent
    /// or hidden there, so a row that only became visible never tells it
    /// existed before.
    pub before_owner: Option<ClassOwner>,
    /// The class owner on the later side; `None` where the row is absent or
    /// hidden there.
    pub after_owner: Option<ClassOwner>,
}

/// A directed edge added to or removed from the disclosed graph.
// v2-guard: plain-data
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct EdgeChange {
    /// The declared relation name.
    pub relation: &'static str,
    pub from: EntityId,
    pub to: EntityId,
    pub kind: EdgeChangeKind,
}

impl<P> PreviewSnapshot<'_, P> {
    /// Disclosed row changes from a published pin to this settled head.
    /// As after landing, the new head fences history on its branch.
    #[inline]
    pub fn diff_from(&self, earlier: &PinnedSnapshot<P>) -> Result<Vec<RowChange>, Error> {
        PinnedSnapshot::diff_from(self.settled, earlier)
    }

    /// Disclosed link changes under the same audience and history checks
    /// as [`Self::diff_from`].
    #[inline]
    pub fn edge_diff_from(&self, earlier: &PinnedSnapshot<P>) -> Result<Vec<EdgeChange>, Error> {
        PinnedSnapshot::edge_diff_from(self.settled, earlier)
    }
}

impl<P> PinnedSnapshot<P> {
    /// Resolve one class hop under this pin's current disclosure fence. A
    /// missing or hidden row answers [`ClassOwner::Undisclosed`].
    #[inline]
    pub fn class_owner(&self, id: EntityId) -> Result<ClassOwner, Error> {
        self.inner.class_owner(id)
    }

    /// Changes to visible endpoint pairs across commits or branches of one
    /// home for the same principal and purpose. Both pins use current rights.
    /// Rewiring a visible identified edge removes one pair and adds another.
    /// Payload changes alone appear only in [row changes](Self::diff_from).
    #[inline]
    pub fn edge_diff_from(&self, earlier: &Self) -> Result<Vec<EdgeChange>, Error> {
        self.inner.edge_changes(&earlier.inner)
    }

    /// Disclosed changes since `earlier`, across branches of one home
    /// for the same principal and purpose.
    #[inline]
    pub fn diff_from(&self, earlier: &Self) -> Result<Vec<RowChange>, Error> {
        self.inner.row_changes(&earlier.inner)
    }
}

impl crate::read::PinnedCore {
    fn class_owner(&self, id: EntityId) -> Result<ClassOwner, Error> {
        self.pinned()?.read(|view| {
            let owner = view.class_owners(&[id])?.into_iter().flatten().next();
            Ok(owner.unwrap_or(ClassOwner::Undisclosed))
        })
    }

    fn edge_changes(&self, earlier: &Self) -> Result<Vec<EdgeChange>, Error> {
        let pinned = self.pinned()?;
        let edges = pinned.snapshot_edge_diff(earlier.pinned()?)?;
        Ok(edges
            .into_iter()
            .filter_map(|edge| {
                Some(EdgeChange {
                    relation: pinned.core.lowered.declared_relation_name(edge.kind)?,
                    from: edge.from,
                    to: edge.to,
                    kind: edge.change,
                })
            })
            .collect())
    }

    fn row_changes(&self, earlier: &Self) -> Result<Vec<RowChange>, Error> {
        let pinned = self.pinned()?;
        pinned.snapshot_diff(earlier.pinned()?, |from, to, diffs| {
            let mut rows = RowChanges::default();
            for diff in diffs {
                rows.note(&pinned.core, &diff);
            }
            rows.between(|entities| Ok((from.class_owners(entities)?, to.class_owners(entities)?)))
        })
    }
}

/// The program rows changed since the view `from` of the same principal, in
/// entity order, each commit judged as it read while it was the head: a row
/// told then is told removed once a witness has left. Names no value. Bound
/// the aspect buffer first, then charge the grouped rows and their field
/// lists to the byte window.
pub(crate) fn changes_between(
    core: &Core,
    view: &ReadView,
    from: &ReadView,
    bytes: usize,
) -> Result<Option<Vec<RowChange>>, Error> {
    let limit = bytes / size_of::<FieldId>();
    let mut rows = RowChanges::default();
    // Only a run past the limit fills a page one longer than it.
    let mut changed: Vec<AspectChange> = Vec::new();
    view.changed_aspect_pages(from, None, limit.saturating_add(1), |page| {
        changed = page;
        Ok::<_, Error>(ControlFlow::Break(()))
    })?;
    if changed.len() > limit {
        return Ok(None);
    }
    for row in changed {
        rows.note_row(core, (row.entity, row.aspect), (row.before, row.after));
    }
    let changes = rows.between(|entities| {
        Ok((
            from.class_owners_then(entities)?,
            view.class_owners_then(entities)?,
        ))
    })?;
    let mut used = std::mem::size_of_val(changes.as_slice());
    for change in &changes {
        if let ChangeKind::Updated { fields } = &change.kind {
            used = used.saturating_add(std::mem::size_of_val(fields.as_slice()));
        }
    }
    Ok((used <= bytes).then_some(changes))
}

/// The class owners of the same rows, before and after.
type Sides = (Vec<Option<ClassOwner>>, Vec<Option<ClassOwner>>);

/// The program rows a run of aspect-row diffs changed, as they accrue.
#[derive(Default)]
pub(super) struct RowChanges(BTreeMap<EntityId, RowChange>);

impl RowChanges {
    pub(crate) fn note(&mut self, core: &Core, diff: &RowDiff) {
        let shown = (diff.before.is_some(), diff.after.is_some());
        self.note_row(core, (diff.entity, diff.aspect), shown);
    }

    pub(super) fn note_row(
        &mut self,
        core: &Core,
        (entity, aspect): (EntityId, SchemaAspectId),
        shown: (bool, bool),
    ) {
        let Ok(layout) = core.lowered.layout(entity.table()) else {
            return;
        };
        let field = layout.field_id(aspect);
        if shown == (false, false)
            || (field.is_none() && aspect != PRESENCE && layout.endpoints != Some(aspect))
        {
            return;
        }
        let change = self.0.entry(entity).or_insert_with(|| RowChange {
            entity,
            row: layout.name,
            before_owner: None,
            after_owner: None,
            kind: ChangeKind::Updated { fields: Vec::new() },
        });
        match (aspect == PRESENCE, shown) {
            (true, (false, true)) => change.kind = ChangeKind::Inserted,
            (true, (true, false)) => change.kind = ChangeKind::Removed,
            _ => {
                if let ChangeKind::Updated { fields } = &mut change.kind {
                    fields.extend(field);
                }
            }
        }
    }

    /// The changes with the owners `resolve` finds on each side.
    fn between(
        self,
        resolve: impl FnOnce(&[EntityId]) -> Result<Sides, worth_relational::Error>,
    ) -> Result<Vec<RowChange>, worth_relational::Error> {
        let entities: Vec<EntityId> = self.0.keys().copied().collect();
        let (before, after) = resolve(&entities)?;
        // `attributed` visits the changes in this same entity order.
        let mut owners = before.into_iter().zip(after);
        Ok(self.attributed(|_| owners.next().unwrap_or_default()))
    }

    /// The changes with their owners as a merge preview landed them.
    pub(super) fn landed(self, owners: &[LandedOwner]) -> Vec<RowChange> {
        self.attributed(|entity| {
            (owners
                .binary_search_by_key(&entity, |owner| owner.entity)
                .ok())
            .and_then(|at| owners.get(at))
            .map_or((None, None), |owner| (owner.before, owner.after))
        })
    }

    /// Every change, in entity order, with the owners `owner` gives its
    /// entity on each side.
    fn attributed(
        self,
        mut owner: impl FnMut(EntityId) -> (Option<ClassOwner>, Option<ClassOwner>),
    ) -> Vec<RowChange> {
        let mut changes = self.into_changes();
        for change in &mut changes {
            (change.before_owner, change.after_owner) = owner(change.entity);
        }
        changes
    }

    fn into_changes(self) -> Vec<RowChange> {
        self.0
            .into_values()
            .map(|mut change| {
                if let ChangeKind::Updated { fields } = &mut change.kind {
                    fields.sort_unstable();
                    fields.dedup();
                    fields.shrink_to_fit();
                }
                change
            })
            .collect()
    }
}
