//! A single decision over the rows and edges changed by a candidate.

use std::cell::Cell;
use std::collections::BTreeSet;

use super::{FollowDirection, RuleCheck, RuleDecl, RuleInput, StoredRow, Violation};
use crate::{
    EntityDecl, EntityId, EntityRef, Error, RelationDecl, ScopeKey, WorthEntity, WorthRelation,
};

/// A program lists these in `rules`. Scoped [`crate::WorthInvariant`]s
/// supply their declaration automatically. For a cross-table check, set
/// `RULE` to [`RuleDecl::changes`] with the watched rows and relations,
/// the permitted keyed reads and a function taking [`RuleChanges`].
// v2-guard: law-trait
pub trait WorthRule: 'static {
    const RULE: RuleDecl;
}

/// A source of changes that triggers one decision per candidate.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Watch(Source);

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Source {
    Rows(&'static EntityDecl),
    Links(
        std::any::TypeId,
        &'static RelationDecl,
        &'static EntityDecl,
        &'static EntityDecl,
    ),
}

impl Watch {
    pub const fn rows<E: WorthEntity>() -> Self {
        Self(Source::Rows(&E::ENTITY))
    }

    pub const fn links<R: WorthRelation>() -> Self {
        Self(Source::Links(
            std::any::TypeId::of::<R>(),
            &R::RELATION,
            &R::From::ENTITY,
            &R::To::ENTITY,
        ))
    }

    /// The watched row type, or the source of a watched relation.
    pub const fn entity(&self) -> &'static EntityDecl {
        match self.0 {
            Source::Rows(entity) | Source::Links(_, _, entity, _) => entity,
        }
    }

    /// A link watch's relation and target. Its source is [`Self::entity`].
    pub const fn link(&self) -> Option<(&'static RelationDecl, &'static EntityDecl)> {
        match self.0 {
            Source::Rows(_) => None,
            Source::Links(_, relation, _, to) => Some((relation, to)),
        }
    }

    /// User-written relation implementations may disagree with the
    /// program's declaration or name endpoints other than their types.
    pub(crate) fn check(
        &self,
        rule: &str,
        relations: &[RelationDecl],
        check_entity: &impl Fn(&EntityDecl) -> Result<(), Error>,
    ) -> Result<(), Error> {
        check_entity(self.entity())?;
        if let Source::Links(id, relation, _, to) = self.0 {
            let declared = relations
                .iter()
                .find(|r| r.name() == relation.name())
                .ok_or_else(|| Error::Undeclared {
                    by: rule.to_owned(),
                    missing: relation.name().to_owned(),
                    list: "relations",
                })?;
            if declared != relation
                || relation.binding().is_some_and(|(ty, _, _)| ty != id)
                || relation.from() != self.entity().name()
                || relation.to() != to.name()
            {
                return Err(Error::invalid(
                    rule,
                    format!(
                        "watch must match relation `{}` and both endpoints",
                        relation.name()
                    ),
                ));
            }
            check_entity(to)?;
        }
        Ok(())
    }
}

/// A row on each side of an edit. A creation has no before image and a
/// deletion has no after image. A move retains both disclosure scopes.
// v2-guard: plain-data
#[derive(Debug)]
pub struct Delta<E: WorthEntity> {
    pub id: EntityRef<E>,
    pub before: Option<E>,
    pub before_scope: Option<ScopeKey>,
    pub after: Option<E>,
    pub after_scope: Option<ScopeKey>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum LinkChange {
    Added,
    Removed,
}

/// A changed pair of endpoints, including those no longer present.
// v2-guard: plain-data
#[derive(Debug)]
pub struct LinkDelta<R: WorthRelation> {
    pub from: EntityRef<R::From>,
    pub to: EntityRef<R::To>,
    pub change: LinkChange,
}

type Images = (Option<StoredRow>, Option<StoredRow>);
type Edge = (u32, EntityId, EntityId, LinkChange);
type Lookup<'a> = dyn Fn(EntityId) -> Result<Option<StoredRow>, Error> + 'a;
type Adjacent<'a> = dyn Fn(u32, FollowDirection, EntityId) -> Result<Vec<EntityId>, Error> + 'a;

/// The net changes from the base to this candidate. Reconciliation
/// supplies every standing watched row and edge as a creation or addition.
/// Reads observe the candidate, including an empty adjacency or missing id.
/// Declare every input that can invalidate the rule as a watch. A keyed
/// read alone fences this decision but does not trigger future decisions.
pub struct RuleChanges<'a> {
    watch: &'static [Watch],
    reads: &'static [EntityDecl],
    rows: &'a [Images],
    edges: &'a [Edge],
    lookup: &'a Lookup<'a>,
    adjacent: &'a Adjacent<'a>,
    denied: Cell<Option<&'static str>>,
}

impl RuleCheck {
    /// Decide one candidate through the declared typed accessors. Even
    /// a callback that discards an undeclared read's error cannot admit it.
    pub fn check_changes(
        &self,
        rows: &[Images],
        edges: &[Edge],
        lookup: &Lookup<'_>,
        adjacent: &Adjacent<'_>,
    ) -> Result<(), Error> {
        let rule = self.rule();
        let (watch, reads, declared) = match rule.input() {
            RuleInput::Changes {
                watch,
                reads,
                check,
            } => (watch, reads, Some(check)),
            RuleInput::BoundChanges { watch, reads } => (watch, reads, None),
            RuleInput::Rows { .. }
            | RuleInput::BoundRows { .. }
            | RuleInput::Nonnegative { .. } => {
                return Err(Error::invalid(rule.name(), "expected a changed-row rule"));
            }
        };
        let changes = RuleChanges {
            watch,
            reads,
            rows,
            edges,
            lookup,
            adjacent,
            denied: Cell::new(None),
        };
        let result = match (declared, self.bound_changes()) {
            (Some(check), _) => check(&changes),
            (None, Some(check)) => check(&changes),
            (None, None) => return Err(super::bound::unbound(rule.name())),
        };
        if let Some(name) = changes.denied.get() {
            return Err(undeclared(name));
        }
        result.map_err(|violation: Violation| Error::RuleViolated {
            rule: rule.name(),
            message: violation.described(),
        })
    }
}

fn undeclared(name: &'static str) -> Error {
    Error::invalid(name, "undeclared changed-row rule input")
}

impl RuleChanges<'_> {
    fn require(&self, allowed: bool, name: &'static str) -> Result<(), Error> {
        if !allowed {
            self.denied.set(Some(name));
            return Err(undeclared(name));
        }
        Ok(())
    }

    /// Each watched row changed, in id order, once even for multi-field edits.
    pub fn changed<E: WorthEntity>(&self) -> Result<Vec<Delta<E>>, Error> {
        self.require(self.watch.contains(&Watch::rows::<E>()), E::ROW_NAME)?;
        let mut deltas = Vec::new();
        for (before, after) in self.rows {
            let (before, after) = (before.as_ref(), after.as_ref());
            let Some(row) = after.or(before) else {
                return Err(Error::invalid(E::ROW_NAME, "missing both row images"));
            };
            if row.entity().table() == E::ENTITY.table() {
                deltas.push(Delta {
                    id: EntityRef::new(row.entity())?,
                    before: before.map(|r| E::from_slots(r.values())).transpose()?,
                    before_scope: before.map(StoredRow::scope_key),
                    after: after.map(|r| E::from_slots(r.values())).transpose()?,
                    after_scope: after.map(StoredRow::scope_key),
                });
            }
        }
        Ok(deltas)
    }

    /// Each added or removed watched edge, in source then target order.
    pub fn links<R: WorthRelation>(&self) -> Result<Vec<LinkDelta<R>>, Error> {
        self.require(self.watch.contains(&Watch::links::<R>()), R::ROW_NAME)?;
        let kind = R::RELATION.kind().get();
        self.edges
            .iter()
            .filter(|edge| edge.0 == kind)
            .map(|&(_, from, to, change)| {
                Ok(LinkDelta {
                    from: EntityRef::new(from)?,
                    to: EntityRef::new(to)?,
                    change,
                })
            })
            .collect()
    }

    /// Union of changed ids and both ends of changed links of this type.
    /// Includes deleted ids. An unchanged endpoint is a seed, never a row edit.
    pub fn seeds<E: WorthEntity>(&self) -> Result<BTreeSet<EntityRef<E>>, Error> {
        self.require(
            self.watch.iter().any(|watch| {
                *watch.entity() == E::ENTITY || watch.link().is_some_and(|(_, to)| *to == E::ENTITY)
            }),
            E::ROW_NAME,
        )?;
        let rows = self
            .rows
            .iter()
            .filter_map(|(a, b)| a.as_ref().or(b.as_ref()).map(StoredRow::entity));
        let ends = self.edges.iter().flat_map(|&(_, from, to, _)| [from, to]);
        rows.chain(ends)
            .filter(|id| id.table() == E::ENTITY.table())
            .map(EntityRef::new)
            .collect()
    }

    /// A tracked point read, including absence. List `E::ENTITY` in the rule's reads.
    pub fn candidate<E: WorthEntity>(&self, id: EntityRef<E>) -> Result<Option<E>, Error> {
        self.require(self.reads.contains(&E::ENTITY), E::ROW_NAME)?;
        (self.lookup)(id.id())?
            .map(|row| E::from_slots(row.values()))
            .transpose()
    }

    /// Current targets of a watched relation, in id order.
    pub fn targets<R: WorthRelation>(
        &self,
        from: EntityRef<R::From>,
    ) -> Result<Vec<EntityRef<R::To>>, Error> {
        self.neighbors::<R, R::To>(from.id(), FollowDirection::Targets)
    }

    /// Current sources of a watched relation, in id order.
    pub fn sources<R: WorthRelation>(
        &self,
        to: EntityRef<R::To>,
    ) -> Result<Vec<EntityRef<R::From>>, Error> {
        self.neighbors::<R, R::From>(to.id(), FollowDirection::Sources)
    }

    fn neighbors<R: WorthRelation, E: WorthEntity>(
        &self,
        id: EntityId,
        direction: FollowDirection,
    ) -> Result<Vec<EntityRef<E>>, Error> {
        self.require(self.watch.contains(&Watch::links::<R>()), R::ROW_NAME)?;
        (self.adjacent)(R::RELATION.kind().get(), direction, id)?
            .into_iter()
            .map(EntityRef::new)
            .collect()
    }
}
