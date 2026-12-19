//! Disclosed row and edge differences between snapshots. Live change
//! streams use the same row classification.

use std::collections::BTreeMap;

use worth_id::{EntityId, SchemaAspectId};
use worth_query_decl::FieldId;
use worth_relational::{EdgeChangeKind, ReadView, RowDiff, WalkDirection, PRESENCE};

use crate::home::Core;
use crate::{Error, PinnedSnapshot};

/// Immediate co-disclosure membership through a single pinned view.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClassOwner {
    Root(EntityId),
    OwnedBy(EntityId),
    /// A visible row outside all classes.
    Unclassed,
    /// Missing or withheld row or owner.
    Undisclosed,
}

impl ClassOwner {
    fn id(self) -> Option<EntityId> {
        match self {
            Self::Root(id) | Self::OwnedBy(id) => Some(id),
            Self::Unclassed | Self::Undisclosed => None,
        }
    }
}

fn class_owner(view: &ReadView, id: EntityId) -> Result<ClassOwner, worth_relational::Error> {
    if !view.exists(id)? {
        return Ok(ClassOwner::Undisclosed);
    }
    let schema = view.schema();
    if !schema.in_disclosure_class(id.table()) {
        return Ok(ClassOwner::Unclassed);
    }
    if schema.disclosure_owner_table(id.table()) {
        return Ok(ClassOwner::Root(id));
    }
    // CoDisclosure::validate admits exactly one inheriting relation out
    // of a child table, its via. Adjacency discloses both endpoints.
    for kind in schema.policy().inheriting() {
        if schema
            .relation(kind.get())
            .is_ok_and(|relation| relation.from() == id.table())
        {
            let owners = view.adjacent((kind.get(), WalkDirection::Out), id, 1)?;
            return Ok(match owners.steps().first() {
                Some(&(_, owner)) => ClassOwner::OwnedBy(owner),
                None => ClassOwner::Undisclosed,
            });
        }
    }
    Ok(ClassOwner::Undisclosed)
}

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

/// One program row that changed. Snapshot and live differences resolve
/// class roots on their respective pins. A merge preview has no committed
/// after-pin and reports edge edits separately via [crate::MergeReview::landed_edges].
// v2-guard: plain-data
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RowChange {
    pub entity: EntityId,
    /// The declared entity the row belongs to.
    pub row: &'static str,
    pub kind: ChangeKind,
    /// Disclosed class root on the earlier pin, including a root itself.
    pub before_owner: Option<EntityId>,
    /// Disclosed class root on the later pin, including a root itself.
    pub after_owner: Option<EntityId>,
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

impl<P> PinnedSnapshot<P> {
    /// Resolve one class hop under this pin's current disclosure fence.
    pub fn class_owner(&self, id: EntityId) -> Result<ClassOwner, Error> {
        self.pinned().read(|view| Ok(class_owner(view, id)?))
    }

    /// Changes to visible endpoint pairs across commits or branches of one
    /// home for the same principal and purpose. Both pins use current rights.
    /// Rewiring a visible identified edge removes one pair and adds another.
    /// Payload changes alone appear only in [row changes](Self::diff_from).
    pub fn edge_diff_from(&self, earlier: &Self) -> Result<Vec<EdgeChange>, Error> {
        let pinned = self.pinned();
        let edges = pinned.snapshot_edge_diff(earlier.pinned())?;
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

    /// Disclosed changes since `earlier`, across branches of one home
    /// for the same principal and purpose.
    pub fn diff_from(&self, earlier: &Self) -> Result<Vec<RowChange>, Error> {
        let pinned = self.pinned();
        pinned.snapshot_diff(earlier.pinned(), |from, to, diffs| {
            let mut rows = RowChanges::default();
            for diff in diffs {
                rows.note(&pinned.core, &diff);
            }
            rows.between(from, to)
        })
    }
}

/// The program rows `view` shows changed since the view `from` of the same
/// principal, in entity order. Bound the aspect buffer first, then
/// charge the grouped rows and their field lists to the byte window.
pub(crate) fn changes_between(
    core: &Core,
    view: &ReadView,
    from: &ReadView,
    bytes: usize,
) -> Result<Option<Vec<RowChange>>, Error> {
    let limit = bytes / size_of::<FieldId>();
    let mut rows = RowChanges::default();
    let within = view.diff_from_within(from, limit, &mut |diff| {
        rows.note(core, &diff);
        Ok(())
    })?;
    if !within {
        return Ok(None);
    }
    let changes = rows.between(from, view)?;
    let mut used = std::mem::size_of_val(changes.as_slice());
    for change in &changes {
        if let ChangeKind::Updated { fields } = &change.kind {
            used = used.saturating_add(std::mem::size_of_val(fields.as_slice()));
        }
    }
    Ok((used <= bytes).then_some(changes))
}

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

    fn between(
        self,
        from: &ReadView,
        to: &ReadView,
    ) -> Result<Vec<RowChange>, worth_relational::Error> {
        let mut changes = self.into_changes();
        for change in &mut changes {
            if !to.schema().in_disclosure_class(change.entity.table()) {
                continue;
            }
            if change.kind != ChangeKind::Inserted {
                change.before_owner = class_owner(from, change.entity)?.id();
            }
            if change.kind != ChangeKind::Removed {
                change.after_owner = class_owner(to, change.entity)?.id();
            }
        }
        Ok(changes)
    }

    pub(crate) fn into_changes(self) -> Vec<RowChange> {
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
