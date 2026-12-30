//! Disclosure for one audience: rights at the selected snapshot, fenced by
//! the current head.

use std::collections::BTreeMap;
use std::sync::{Mutex, PoisonError};
use worth_id::{BranchId, EntityId, ScopeKey};
use worth_value::Value;

use super::basis::{Basis, Witness};
use super::{DisclosedRow, FieldPolicy, RowDisclosure, RowShape};
use crate::facts::{Ability, Rights, RowRef};
use crate::rebac::{Access, Audience, PartitionAccess};
use crate::Error;

/// Row and field disclosure for one audience.
///
/// A read pinned at an older snapshot uses only the rights it held there that
/// it still holds at the current head, so a revocation at the head hides rows
/// from every older read at once.
#[derive(Clone, Debug)]
pub struct Disclosure<'a> {
    selected: Access<'a>,
    head: Option<Access<'a>>,
    observed: Option<&'a DisclosureReads>,
}

impl<'a> Disclosure<'a> {
    /// Disclosure at a snapshot that is the current head.
    pub fn at_head(head: Access<'a>) -> Self {
        Self {
            selected: head,
            head: None,
            observed: None,
        }
    }

    /// Disclosure at an older `selected` snapshot, fenced by the rights the
    /// same principal holds at `head`.
    pub fn fenced(selected: Access<'a>, head: Access<'a>) -> Result<Self, Error> {
        if selected.audience().principal() != head.audience().principal() {
            return Err(Error::AudienceMismatch {
                selected: selected.audience().principal(),
                head: head.audience().principal(),
            });
        }
        Ok(Self {
            selected,
            head: Some(head),
            observed: None,
        })
    }

    /// Retain the positive decisions that this answer relies on. Hidden
    /// candidates contribute nothing, including to an empty query result.
    pub fn recording(mut self, observed: &'a DisclosureReads) -> Self {
        self.observed = Some(observed);
        self
    }

    /// A settled row is never noted itself: the head may have replaced or
    /// retracted it, which withdraws nothing the audience may read.
    fn note(&self, basis: &Basis, needed: Rights) {
        let Some(observed) = self.observed else {
            return;
        };
        let branch = self.audience().branch();
        match basis {
            Basis::Own(row) => observed.require(branch, *row, needed),
            Basis::Every(witnesses) => {
                for witness in witnesses {
                    let (entity, pinned) = (witness.entity, witness.pinned);
                    observed.note(branch, Requirement::Witness { entity, pinned }, needed);
                }
            }
        }
    }

    fn basis(&self, row: RowRef) -> Result<Basis, Error> {
        Basis::of(row, &self.selected, self.head.as_ref())
    }

    pub fn audience(&self) -> Audience {
        self.selected.audience()
    }

    /// The rights that govern `row`:
    /// [`effective_rights`](crate::effective_rights) of the selected
    /// snapshot and the head. A row settled from others has the read rights
    /// held on every one of them, each judged where that snapshot places it.
    pub fn rights(&self, row: RowRef) -> Result<Rights, Error> {
        let basis = self.basis(row)?;
        let rights = basis.rights(&self.selected, self.head.as_ref())?;
        self.note(&basis, rights);
        Ok(rights)
    }

    /// Rely on `entity` as a witness of an answer computed earlier, which
    /// read it with `needed` in partition `last`. False when this audience
    /// may no longer read it, in this snapshot or at the head.
    pub fn rely_on_witness(
        &self,
        entity: EntityId,
        last: ScopeKey,
        needed: Rights,
    ) -> Result<bool, Error> {
        let pinned = self.selected.placement(entity)?.unwrap_or(last);
        let witness = Witness::at(entity, pinned, self.head.as_ref())?;
        if !witness.allows(&self.selected, self.head.as_ref(), needed)? {
            return Ok(false);
        }
        self.note(&Basis::Every(vec![witness]), needed);
        Ok(true)
    }

    /// Whether the audience may use every right in `needed` on `row`: held
    /// at the selected snapshot and still held at the head. Like
    /// [`Access::decide`], it stops at the first ancestors whose allows cover
    /// `needed` when no deny can reach the audience.
    pub fn allows(&self, row: RowRef, needed: Rights) -> Result<bool, Error> {
        let basis = self.basis(row)?;
        let allowed = basis.allows(&self.selected, self.head.as_ref(), needed)?;
        if allowed {
            self.note(&basis, needed);
        }
        Ok(allowed)
    }

    /// The disclosure of a row of `shape`.
    pub fn row(&self, row: RowRef, shape: &RowShape) -> Result<RowDisclosure, Error> {
        let basis = self.basis(row)?;
        let rights = basis.rights(&self.selected, self.head.as_ref())?;
        let decision = RowDisclosure::from_rights(rights, shape);
        if self.observed.is_some() && decision.is_visible() {
            // Only held abilities are noted, so the set never outgrows the
            // rights it is drawn from, however many fields the shape gates.
            let mut used = Rights::NONE.with(Ability::Read);
            for policy in shape.policies() {
                let ability = match policy {
                    FieldPolicy::Open => continue,
                    FieldPolicy::Sensitive => Ability::ReadSensitive,
                    FieldPolicy::Capability(id) => Ability::Custom(*id),
                    FieldPolicy::Secret => Ability::Reveal,
                };
                if rights.contains(ability) {
                    used = used.with(ability);
                }
            }
            self.note(&basis, used.intersect(rights));
        }
        Ok(decision)
    }

    /// The row as the audience observes it, or `None` when it is hidden.
    pub fn project(
        &self,
        row: RowRef,
        shape: &RowShape,
        values: &[Value],
    ) -> Result<Option<DisclosedRow>, Error> {
        DisclosedRow::project(row, shape, &self.row(row, shape)?, values)
    }

    /// The row as the audience observes it for change detection: `None`
    /// when it is hidden, and when the audience observes none of its fields
    /// (each withheld, or a secret seen only as its summary), present or
    /// not, so a diff, a landing or a wake never tells whether such a row
    /// is set (S8). A row of no fields (an entity's presence) is observed
    /// wherever it is visible.
    pub fn project_observed(
        &self,
        row: RowRef,
        shape: &RowShape,
        values: &[Value],
    ) -> Result<Option<DisclosedRow>, Error> {
        let projected = DisclosedRow::project(row, shape, &self.row(row, shape)?, values)?;
        Ok(projected.filter(DisclosedRow::observed))
    }

    /// How the rows of `scope` look when each needs `needs`, at both the
    /// selected snapshot and the head.
    pub fn partition_access(&self, scope: ScopeKey, needs: Rights) -> PartitionAccess {
        let selected = self.selected.partition_access(scope, needs);
        let head = self.head.as_ref().map_or(PartitionAccess::Whole, |head| {
            head.partition_access(scope, needs)
        });
        match (selected, head) {
            (PartitionAccess::Hidden, _) | (_, PartitionAccess::Hidden) => PartitionAccess::Hidden,
            (PartitionAccess::Whole, PartitionAccess::Whole) => {
                if let Some(observed) = self.observed {
                    observed.note(self.audience().branch(), Requirement::Whole(scope), needs);
                }
                PartitionAccess::Whole
            }
            _ => PartitionAccess::PerRow,
        }
    }
}

/// A whole-partition summary depends on every contributing row, including
/// matches outside a ranked page and the inputs to a merge gate.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
enum Requirement {
    Row(RowRef),
    Whole(ScopeKey),
    /// A row some settled row in the answer was computed from. It has no
    /// [`RowRef`], so the head can only be asked about its partition there.
    Witness {
        entity: EntityId,
        pinned: ScopeKey,
    },
}

/// Positive disclosure decisions used by one answer. A Home row can depend on
/// MAIN even when the answer was requested from a different branch.
#[derive(Debug, Default)]
pub struct DisclosureReads(Mutex<BTreeMap<(BranchId, Requirement), Rights>>);

impl DisclosureReads {
    /// Adopt an accepted proposal's decisions without holding both locks.
    pub fn include(&self, proposal: &Self) {
        let reads = proposal
            .0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        for ((branch, requirement), needed) in reads {
            self.note(branch, requirement, needed);
        }
    }

    /// Include an explicit requirement such as an action's subject ability.
    pub fn require(&self, branch: BranchId, row: RowRef, needed: Rights) {
        self.note(branch, Requirement::Row(row), needed);
    }

    fn note(&self, branch: BranchId, requirement: Requirement, needed: Rights) {
        if !needed.is_empty() {
            let mut reads = self.0.lock().unwrap_or_else(PoisonError::into_inner);
            let rights = reads.entry((branch, requirement)).or_default();
            *rights = rights.union(needed);
        }
    }

    /// The witnesses this answer relied on in `branch`, with the partition
    /// each was read in and the rights used. An answer kept for later has to
    /// keep them: see [`Disclosure::rely_on_witness`].
    pub fn witnesses(&self, branch: BranchId) -> Vec<(EntityId, ScopeKey, Rights)> {
        let reads = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let noted = reads.iter().filter(|((on, _), _)| *on == branch);
        noted
            .filter_map(|((_, requirement), &needed)| match requirement {
                Requirement::Witness { entity, pinned } => Some((*entity, *pinned, needed)),
                Requirement::Row(_) | Requirement::Whole(_) => None,
            })
            .collect()
    }

    /// Ordinary rows also become witnesses when an answer leaves the
    /// audience it was computed for. A partition summary or a cross-branch
    /// observation cannot be represented by a list of branch rows.
    pub fn answer_rows(&self, branch: BranchId) -> Option<Vec<(EntityId, ScopeKey, Rights)>> {
        let reads = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let mut rows = Vec::new();
        for (&(on, requirement), &needed) in reads.iter() {
            if on != branch {
                return None;
            }
            match requirement {
                Requirement::Row(row) => rows.push((row.entity(), row.scope(), needed)),
                Requirement::Witness { .. } => {}
                Requirement::Whole(_) => return None,
            }
        }
        Some(rows)
    }

    /// Re-decide only the dependencies of this branch, outside the lock.
    pub fn still_allowed(&self, head: &Disclosure<'_>) -> Result<bool, Error> {
        self.stand(head, |_| true)
    }

    /// [`still_allowed`](Self::still_allowed) for the witnesses alone. A
    /// witness can move with the audience's grants and relations unchanged,
    /// so an equal posture says nothing about these.
    pub fn witnesses_still_allowed(&self, head: &Disclosure<'_>) -> Result<bool, Error> {
        self.stand(head, |requirement| {
            matches!(requirement, Requirement::Witness { .. })
        })
    }

    fn stand(
        &self,
        head: &Disclosure<'_>,
        judged: impl Fn(&Requirement) -> bool,
    ) -> Result<bool, Error> {
        let branch = head.audience().branch();
        let reads: Vec<_> = (self.0.lock())
            .unwrap_or_else(PoisonError::into_inner)
            .iter()
            .filter(|((on, requirement), _)| *on == branch && judged(requirement))
            .map(|((_, requirement), needed)| (*requirement, *needed))
            .collect();
        for (requirement, needed) in reads {
            let allowed = match requirement {
                Requirement::Row(row) => head.allows(row, needed)?,
                Requirement::Whole(scope) => {
                    head.partition_access(scope, needed) == PartitionAccess::Whole
                }
                Requirement::Witness { entity, pinned } => {
                    head.rely_on_witness(entity, pinned, needed)?
                }
            };
            if !allowed {
                return Ok(false);
            }
        }
        Ok(true)
    }
}
