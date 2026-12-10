//! Deciding for an audience no deny can reach: allows only accumulate, so
//! the first point where they cover the request decides it.

use std::collections::{BTreeSet, VecDeque};

use worth_id::EntityId;

use super::tally::Tally;
use super::{Access, Decision, DenialReason};
use crate::facts::{Grant, GrantTarget, Rights, RowRef};
use crate::Error;

/// Whether the targets visited so far settle the request.
enum Progress {
    /// Their allows cover every needed right.
    Covered,
    /// A deny turned up after all; only the complete traversal may decide.
    DenySeen,
    Open,
}

/// The allows folded so far, against what the request needs.
struct Search<'s, 'a> {
    access: &'s Access<'a>,
    needed: Rights,
    allowed: Rights,
    grants: Vec<Grant>,
}

impl Search<'_, '_> {
    fn visit(&mut self, target: GrantTarget) -> Progress {
        let tally: Tally = self.access.target_tally(target, &mut self.grants);
        self.fold(tally)
    }

    /// Folds what one point of the walk allows and denies.
    fn fold(&mut self, tally: Tally) -> Progress {
        if !tally.deny.is_empty() {
            return Progress::DenySeen;
        }
        self.allowed = self.allowed.union(tally.allow);
        if self.allowed.covers(self.needed) {
            Progress::Covered
        } else {
            Progress::Open
        }
    }
}

impl Access<'_> {
    /// The decision for `needed` on `row` when the reader vouched that no
    /// subject holds a live deny: the row's path rules (which no voucher
    /// covers, so any deny among them hands over to the complete traversal),
    /// the denies on the branch, the row's scope and entity first, then its
    /// ancestors breadth-first, stopping at the first target whose allows
    /// complete `needed`. `None` when a deny is met anyway: the voucher was
    /// wrong, so the complete traversal decides instead.
    pub(super) fn decide_deny_free(
        &self,
        row: RowRef,
        needed: Rights,
    ) -> Result<Option<Decision>, Error> {
        let mut search = Search {
            access: self,
            needed,
            allowed: Rights::NONE,
            grants: Vec::new(),
        };
        let mut progress = search.fold(self.path_tally(row.entity())?);
        if matches!(progress, Progress::Open) {
            progress = search.fold(self.branch_row_share());
        }
        let near = [
            GrantTarget::Scope(row.scope()),
            GrantTarget::Entity(row.entity()),
        ];
        for target in near {
            if !matches!(progress, Progress::Open) {
                break;
            }
            progress = search.visit(target);
        }
        if matches!(progress, Progress::Open) {
            progress = self.search_ancestors(row.entity(), &mut search)?;
        }
        Ok(match progress {
            Progress::Covered if !self.conflicts_on(row.entity()).intersect(needed).is_empty() => {
                Some(Decision::Denied(DenialReason::ConflictOfInterest))
            }
            Progress::Covered => Some(Decision::Allowed),
            Progress::Open => Some(Decision::Denied(DenialReason::NotGranted)),
            Progress::DenySeen => None,
        })
    }

    /// Visits `entity`'s ancestors nearest first until the search settles.
    /// Without a maintained closure, each entity is expanded at most once,
    /// and discovering more entities than the policy's budget (counting
    /// `entity`) fails closed before the excess one is visited. A complete
    /// traversal expands every discovered entity, so this search fails only
    /// where the complete traversal of [`inherited_tally`] would fail too.
    ///
    /// [`inherited_tally`]: Access::inherited_tally
    fn search_ancestors(
        &self,
        entity: EntityId,
        search: &mut Search<'_, '_>,
    ) -> Result<Progress, Error> {
        if let Some(inheritance) = self.authorizer.inheritance_closure() {
            for ancestor in inheritance.reachable_from(entity) {
                let progress = search.visit(GrantTarget::Entity(ancestor));
                if !matches!(progress, Progress::Open) {
                    return Ok(progress);
                }
            }
            return Ok(Progress::Open);
        }
        if self.authorizer.policy().inheriting().is_empty() {
            return Ok(Progress::Open);
        }
        let budget = self.authorizer.policy().traversal_budget();
        if budget == 0 {
            return Err(Error::TraversalBudgetExceeded { budget });
        }
        let mut seen = BTreeSet::from([entity]);
        let mut frontier = VecDeque::from([entity]);
        let mut parents = Vec::new();
        while let Some(node) = frontier.pop_front() {
            parents.clear();
            self.authorizer.parents_of(node, &mut parents);
            for &parent in &parents {
                if !seen.insert(parent) {
                    continue;
                }
                if seen.len() > budget {
                    return Err(Error::TraversalBudgetExceeded { budget });
                }
                let progress = search.visit(GrantTarget::Entity(parent));
                if !matches!(progress, Progress::Open) {
                    return Ok(progress);
                }
                frontier.push_back(parent);
            }
        }
        Ok(Progress::Open)
    }
}
