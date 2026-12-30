use crate::commit::DbRoot;
use crate::git::CommitNode;
use crate::Error;
use std::collections::BTreeSet;
use worth_authz::AuthorSet;
use worth_id::{CommitId, EntityId};

/// Why a reader cannot establish readiness from the available evidence.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ReadinessReason {
    SubjectUnavailable,
    CaseChanged(&'static str),
    CaseUnavailable,
    CaseExpired,
    AnswerNotCurrent,
    AccountIdentitiesHidden,
    HistoryBoundExceeded,
    AuthorsUnknown,
}

use crate::rows::{phase_stamp, presence_key, AUTHORED};
use worth_authz::ApprovalSubject;

/// The final flag certifies an ordinary linear branch contribution.
/// Quorums still count all authors behind replay and merge commits.
pub fn authors_of(
    root: &DbRoot,
    subject: ApprovalSubject,
    bases: &[CommitId],
) -> Result<(AuthorSet, Option<ReadinessReason>, bool), Error> {
    let result = match subject {
        ApprovalSubject::Entity { branch, entity } => {
            entity_authors(root, branch, entity).map(|a| (a, false))
        }
        ApprovalSubject::BranchSource { source_head, .. } => {
            branch_authors(root, source_head, bases)
        }
    };
    match result {
        Err(Error::Merge(worth_merge::Error::WalkBudgetExhausted)) => Ok((
            AuthorSet::Unknown,
            Some(ReadinessReason::HistoryBoundExceeded),
            false,
        )),
        Ok((AuthorSet::Unknown, _)) => Ok((
            AuthorSet::Unknown,
            Some(ReadinessReason::AuthorsUnknown),
            false,
        )),
        result => {
            let (authors, linear) = result?;
            Ok((authors, None, linear))
        }
    }
}

fn branch_authors(
    root: &DbRoot,
    from: CommitId,
    bases: &[CommitId],
) -> Result<(AuthorSet, bool), Error> {
    let mut authors = CommitAuthors::default();
    // Branch contributions share the history walk budget across ranges
    // and replay origins. Entity approvals use author_commits separately.
    let mut remaining = root.graph.limits.history_visits;
    if bases.is_empty() || !authors.record_range(root, from, bases, &mut remaining)? {
        return Ok((AuthorSet::Unknown, false));
    }
    let linear = !authors.merged && authors.replays.is_empty() && !authors.actors.is_empty();
    Ok((authors.finish(root, None, remaining)?, linear))
}

fn entity_authors(
    root: &DbRoot,
    branch: worth_id::BranchId,
    entity: EntityId,
) -> Result<AuthorSet, Error> {
    // Follow both parents only through the lifetime of this entity.
    // An unrelated commit never supplies an author.
    let limit = root.graph.limits.author_commits;
    let mut pending = vec![root.reference(branch)?.head];
    let mut seen = BTreeSet::new();
    let mut authors = CommitAuthors::default();
    while let Some(id) = pending.pop() {
        if !seen.insert(id) {
            continue;
        }
        if seen.len() > limit {
            return Err(worth_merge::Error::WalkBudgetExhausted.into());
        }
        let node = root.commit(id)?;
        let rows = &node.snapshot.rows;
        let Some(placement) = rows.placement(entity)? else {
            continue;
        };
        let Some(bundle) = rows.bundle(&presence_key(placement, entity))? else {
            return Ok(AuthorSet::Unknown);
        };
        // Each commit clock exceeds both parents. The bundle stamp
        // covers removed aspects too, without loading the write log.
        if bundle.newest() >= phase_stamp(node.clock, AUTHORED) && !authors.record(&node) {
            return Ok(AuthorSet::Unknown);
        }
        pending.extend(&node.parents);
    }
    authors.finish(root, Some(entity), limit - seen.len())
}

/// Record the actor and follow each replay origin once. Merge reviews
/// include whole contributions. Actions restrict them to one subject.
#[derive(Default)]
struct CommitAuthors {
    actors: BTreeSet<EntityId>,
    replays: Vec<CommitId>,
    merged: bool,
}

impl CommitAuthors {
    fn record(&mut self, node: &CommitNode) -> bool {
        let Some(meta) = node.meta.account() else {
            return false;
        };
        self.merged |= node.parents.len() != 1;
        self.actors.insert(meta.actor);
        self.replays.extend(meta.replayed_from);
        true
    }

    fn record_range(
        &mut self,
        root: &DbRoot,
        from: CommitId,
        bases: &[CommitId],
        remaining: &mut usize,
    ) -> Result<bool, Error> {
        // With criss-cross ancestry a contribution must be outside *all*
        // common histories. A union would include already landed authors.
        let Some((first, others)) = bases.split_first() else {
            return Ok(false);
        };
        let mut range = root.graph.exclusive_with_budget(from, *first, remaining)?;
        for base in others {
            let ids: BTreeSet<_> = root
                .graph
                .exclusive_with_budget(from, *base, remaining)?
                .into_iter()
                .map(|node| node.ordinal)
                .collect();
            range.retain(|node| ids.contains(&node.ordinal));
        }
        Ok(range.iter().all(|node| self.record(node)))
    }

    /// A replay applies the delta relative to the mainline parent.
    /// Charge source ancestry to the same walk as the action subject.
    fn record_contributions(
        &mut self,
        root: &DbRoot,
        (first, other): (CommitId, CommitId),
        subject: Option<EntityId>,
        remaining: &mut usize,
    ) -> Result<bool, Error> {
        let Some(entity) = subject else {
            return self.record_range(root, other, &[first], remaining);
        };
        if *remaining == 0 {
            return Err(worth_merge::Error::WalkBudgetExhausted.into());
        }
        let commits = root.graph.exclusive_with_budget(other, first, remaining)?;
        for commit in commits {
            let touched = commit
                .writes
                .load()?
                .iter()
                .any(|write| write.key.bundled() && write.key.entity() == entity);
            if touched && !self.record(&commit) {
                return Ok(false);
            }
        }
        Ok(true)
    }

    fn finish(
        mut self,
        root: &DbRoot,
        subject: Option<EntityId>,
        mut remaining: usize,
    ) -> Result<AuthorSet, Error> {
        if subject.is_some() && self.actors.is_empty() {
            return Ok(AuthorSet::Unknown);
        }
        let mut seen = BTreeSet::new();
        while let Some(id) = self.replays.pop() {
            if !seen.insert(id) {
                continue;
            }
            if remaining == 0 {
                return Err(worth_merge::Error::WalkBudgetExhausted.into());
            }
            remaining -= 1;
            let node = root.commit(id)?;
            if !self.record(&node) {
                return Ok(AuthorSet::Unknown);
            }
            let Some((first, others)) = node.parents.split_first() else {
                continue;
            };
            for other in others {
                if !self.record_contributions(root, (*first, *other), subject, &mut remaining)? {
                    return Ok(AuthorSet::Unknown);
                }
            }
        }
        Ok(AuthorSet::Known(self.actors))
    }
}
