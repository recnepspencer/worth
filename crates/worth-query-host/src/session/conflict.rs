//! Unified conflict vocabulary for merge, revert, and cherry-pick reviews.

use std::collections::BTreeSet;
use std::sync::Arc;
use worth_id::{BranchId, CommitId, EntityId, SchemaAspectId};
use worth_query_decl::lowering::{FieldId, FieldRef, FieldType, WorthEntity, WorthRelation};
use worth_query_decl::EntityRef;
use worth_query_settle::EntityLayout;
use worth_relational::{
    ConflictKind, DerivedChoice, DerivedDispute, MergeConflict as RawConflict, RowKey, Side,
};

use crate::home::Core;
use crate::Error;

/// Exact private conflict identity sealed inside [`ConflictSeal`].
#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) enum ConflictKey {
    Row(RowKey),
    Lifecycle(EntityId),
    Derived(DerivedDispute),
    Policy(EntityId),
}

/// Opaque review-binding seal carried inside a [`Conflict`]. Prevents external
/// forging and binds every conflict handle to the [`ConflictReview`](crate::ConflictReview)
/// that issued it, without leaking pointer identity across twin-world comparisons.
#[derive(Clone)]
pub struct ConflictSeal {
    review: Arc<()>,
    key: ConflictKey,
}

impl ConflictSeal {
    fn new(review: &Arc<()>, key: ConflictKey) -> Self {
        Self {
            review: Arc::clone(review),
            key,
        }
    }
}

impl PartialEq for ConflictSeal {
    fn eq(&self, other: &Self) -> bool {
        self.key == other.key
    }
}

impl Eq for ConflictSeal {}

impl std::fmt::Debug for ConflictSeal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("ConflictSeal")
    }
}

/// Which branch-history operation a [`ConflictReview`](crate::ConflictReview) covers.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum HistoryOperation {
    Merge,
    Revert,
    CherryPick,
}

/// Target passed to [`SessionBranches::review`](crate::SessionBranches::review).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ReviewTarget {
    /// Review merging `source` branch into the session's current branch.
    Merge(BranchId),
    /// Review reverting `commit` on the session's current branch.
    Revert(CommitId),
    /// Review cherry-picking `commit` onto the session's current branch.
    CherryPick(CommitId),
}

/// One resolution passed to [`ConflictReview::resolve`](crate::ConflictReview::resolve).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Resolution {
    /// Keep one branch side (`Side::Target` / `Side::Source`; on a revert,
    /// `Side::Target` keeps the current head and `Side::Source` restores before).
    Side(Side),
    /// Select a declared direction for a derived relation conflict.
    Derived(DerivedChoice),
}

impl From<Side> for Resolution {
    fn from(side: Side) -> Self {
        Self::Side(side)
    }
}

impl From<DerivedChoice> for Resolution {
    fn from(choice: DerivedChoice) -> Self {
        Self::Derived(choice)
    }
}

/// One disclosed conflict in a [`ConflictReview`](crate::ConflictReview).
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Conflict {
    /// Concurrent edits to a declared field.
    Field {
        entity: EntityId,
        row: &'static str,
        field: &'static str,
        field_id: FieldId,
        seal: ConflictSeal,
    },
    /// Structural relation/placement conflict, or a derived relation direction choice.
    Relation {
        entity: EntityId,
        directions: Option<[DerivedChoice; 2]>,
        seal: ConflictSeal,
    },
    /// Unique-key claim collision.
    Unique {
        entity: EntityId,
        seal: ConflictSeal,
    },
    /// Persistent name lineage or holder conflict.
    Name {
        entity: EntityId,
        seal: ConflictSeal,
    },
    /// Edit against deletion (resolves the entire lifecycle bundle for `entity`).
    Delete {
        entity: EntityId,
        edited_side: Side,
        seal: ConflictSeal,
    },
    /// Program law or policy conflict (cannot be resolved by picking a side).
    Policy {
        entity: EntityId,
        seal: ConflictSeal,
    },
}

impl Conflict {
    /// The entity this conflict concerns.
    pub fn entity(&self) -> EntityId {
        match *self {
            Self::Field { entity, .. }
            | Self::Relation { entity, .. }
            | Self::Unique { entity, .. }
            | Self::Name { entity, .. }
            | Self::Delete { entity, .. }
            | Self::Policy { entity, .. } => entity,
        }
    }

    /// If this is a [`Self::Field`] conflict on `field`, return its typed entity reference.
    pub fn matches_field<E: WorthEntity, T: FieldType, const I: u16>(
        &self,
        field: FieldRef<E, T, I>,
    ) -> Option<EntityRef<E>> {
        match *self {
            Self::Field {
                entity, field_id, ..
            } if field_id == field.id() => EntityRef::new(entity).ok(),
            Self::Field { .. }
            | Self::Relation { .. }
            | Self::Unique { .. }
            | Self::Name { .. }
            | Self::Delete { .. }
            | Self::Policy { .. } => None,
        }
    }

    /// The authored edge for a derived relation direction, if offered.
    pub fn alternative<R: WorthRelation>(
        &self,
        choice: impl Into<DerivedChoice>,
    ) -> Option<(EntityRef<R::From>, EntityRef<R::To>)> {
        let ConflictKey::Derived(dispute) = self.seal().key else {
            return None;
        };
        let edge = dispute.alternative(choice.into())?;
        (edge.kind == R::RELATION.kind().get()).then_some((
            EntityRef::new(edge.from).ok()?,
            EntityRef::new(edge.to).ok()?,
        ))
    }

    pub(super) fn key(&self) -> &ConflictKey {
        &self.seal().key
    }

    fn seal(&self) -> &ConflictSeal {
        match self {
            Self::Field { seal, .. }
            | Self::Relation { seal, .. }
            | Self::Unique { seal, .. }
            | Self::Name { seal, .. }
            | Self::Delete { seal, .. }
            | Self::Policy { seal, .. } => seal,
        }
    }
}

/// Internal mapping from public [`Conflict`] items to underlying relational disputes.
#[derive(Clone)]
pub(super) enum Entry {
    Row(RawConflict),
    Lifecycle(Vec<RawConflict>),
    Derived(DerivedDispute),
    Policy(EntityId),
}

impl Entry {
    fn matches(&self, key: &ConflictKey) -> bool {
        match (self, key) {
            (Self::Row(raw), ConflictKey::Row(row_key)) => raw.row_key() == *row_key,
            (Self::Lifecycle(rows), ConflictKey::Lifecycle(entity)) => {
                rows.first().is_some_and(|r| r.entity() == *entity)
            }
            (Self::Derived(dispute), ConflictKey::Derived(other)) => dispute == other,
            (Self::Policy(entity), ConflictKey::Policy(other)) => entity == other,
            (
                Self::Row(_) | Self::Lifecycle(_) | Self::Derived(_) | Self::Policy(_),
                ConflictKey::Row(_)
                | ConflictKey::Lifecycle(_)
                | ConflictKey::Derived(_)
                | ConflictKey::Policy(_),
            ) => false,
        }
    }
}

#[derive(Clone)]
pub(super) struct Disputes {
    token: Arc<()>,
    pub(super) items: Vec<Conflict>,
    pub(super) entries: Vec<Entry>,
    pub(super) raw_rows: Vec<RawConflict>,
    pub(super) raw_derived: Vec<DerivedDispute>,
}

impl Disputes {
    pub(super) fn issue(core: &Core, raw: &[RawConflict], derived: Vec<DerivedDispute>) -> Self {
        Self::issue_with_token(Arc::new(()), core, raw, derived)
    }

    pub(super) fn reissue(
        &self,
        core: &Core,
        raw: &[RawConflict],
        derived: Vec<DerivedDispute>,
    ) -> Self {
        Self::issue_with_token(Arc::clone(&self.token), core, raw, derived)
    }

    fn issue_with_token(
        token: Arc<()>,
        core: &Core,
        raw: &[RawConflict],
        derived: Vec<DerivedDispute>,
    ) -> Self {
        let mut items = Vec::new();
        let mut entries = Vec::new();
        let mut seen_lifecycle = BTreeSet::new();

        for conflict in raw {
            if let Some(edited_side) = conflict.edited_side() {
                if seen_lifecycle.insert(conflict.entity()) {
                    let bundle: Vec<RawConflict> = raw
                        .iter()
                        .copied()
                        .filter(|c| c.entity() == conflict.entity() && c.edited_side().is_some())
                        .collect();
                    items.push(Conflict::Delete {
                        entity: conflict.entity(),
                        edited_side,
                        seal: ConflictSeal::new(&token, ConflictKey::Lifecycle(conflict.entity())),
                    });
                    entries.push(Entry::Lifecycle(bundle));
                }
                continue;
            }
            if conflict.kind() == ConflictKind::Law {
                items.push(Conflict::Policy {
                    entity: conflict.entity(),
                    seal: ConflictSeal::new(&token, ConflictKey::Policy(conflict.entity())),
                });
                entries.push(Entry::Policy(conflict.entity()));
                continue;
            }
            if let Some((layout, field_idx)) =
                field_named(core, conflict.entity(), conflict.aspect())
                && let (Ok(pos), Some(decl)) =
                    (u16::try_from(field_idx), layout.fields().get(field_idx))
            {
                items.push(Conflict::Field {
                    entity: conflict.entity(),
                    row: layout.name(),
                    field: decl.name(),
                    field_id: FieldId::new(layout.name(), pos),
                    seal: ConflictSeal::new(&token, ConflictKey::Row(conflict.row_key())),
                });
                entries.push(Entry::Row(*conflict));
                continue;
            }
            let seal = ConflictSeal::new(&token, ConflictKey::Row(conflict.row_key()));
            let item = match conflict.kind() {
                ConflictKind::Naming
                | ConflictKind::OccurrenceCollision
                | ConflictKind::HolderCollision => Conflict::Name {
                    entity: conflict.entity(),
                    seal,
                },
                ConflictKind::BothModified
                | ConflictKind::PlacementConflict
                | ConflictKind::ModifyDelete
                | ConflictKind::CounterOutOfRange
                | ConflictKind::Law
                | ConflictKind::BasesDisagree
                | ConflictKind::Manual => {
                    if conflict.row_key().cluster() == worth_relational::SystemCluster::Unique.id()
                    {
                        Conflict::Unique {
                            entity: conflict.entity(),
                            seal,
                        }
                    } else {
                        Conflict::Relation {
                            entity: conflict.entity(),
                            directions: None,
                            seal,
                        }
                    }
                }
            };
            items.push(item);
            entries.push(Entry::Row(*conflict));
        }

        for dispute in &derived {
            items.push(Conflict::Relation {
                entity: dispute.subject(),
                directions: Some(dispute.directions()),
                seal: ConflictSeal::new(&token, ConflictKey::Derived(*dispute)),
            });
            entries.push(Entry::Derived(*dispute));
        }

        Self {
            token,
            items,
            entries,
            raw_rows: raw.to_vec(),
            raw_derived: derived,
        }
    }

    pub(super) fn check_token(&self, conflict: &Conflict) -> Result<(), Error> {
        if !Arc::ptr_eq(&self.token, &conflict.seal().review) {
            return Err(worth_relational::Error::MergePlanChanged.into());
        }
        Ok(())
    }

    pub(super) fn lookup(&self, conflict: &Conflict) -> Result<&Entry, Error> {
        self.check_token(conflict)?;
        let target = &conflict.seal().key;
        self.entries
            .iter()
            .find(|entry| entry.matches(target))
            .ok_or_else(|| worth_relational::Error::MergePlanChanged.into())
    }
}

fn field_named(
    core: &Core,
    entity: EntityId,
    aspect: SchemaAspectId,
) -> Option<(&EntityLayout, usize)> {
    let layout = core.lowered.layout(entity.table()).ok()?;
    Some((layout, layout.field_of(aspect)?))
}
